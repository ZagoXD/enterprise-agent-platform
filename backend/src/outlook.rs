mod graph;
mod mcp;

use crate::{ApiError, ApiResult, App, auth::Session, bad, config, llm, missing};
use axum::{
    Extension, Json, Router,
    extract::{Path, Query, State},
    http::{StatusCode, header},
    response::{IntoResponse, Redirect, Response},
    routing::{delete, get, post},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use uuid::Uuid;

pub fn routes() -> Router<App> {
    Router::new()
        .route("/api/outlook", get(status).delete(disconnect))
        .route("/api/outlook/connect", post(connect))
        .route("/api/outlook/callback", get(callback))
        .route("/api/outlook/mcp", post(mcp::http))
        .route("/api/outlook/drafts/{id}/send", post(send))
        .route("/api/outlook/drafts/{id}", delete(discard))
}

const DISCONNECTED: ApiError = ApiError(
    StatusCode::CONFLICT,
    "Vincule o Outlook nesta sessão antes de consultar a caixa.",
);

fn unavailable() -> ApiError {
    ApiError(
        StatusCode::BAD_GATEWAY,
        "O Outlook está indisponível no momento.",
    )
}

fn mode() -> String {
    config("OUTLOOK_MODE", "mock")
}

pub fn check_configuration() -> Result<(), &'static str> {
    match mode().as_str() {
        "mock" => println!("Outlook simulado ativo."),
        "real" => {
            let settings = graph::Config::load().map_err(|error| error.1)?;
            println!(
                "Configuração local do Outlook validada. Callback: {}",
                settings.callback()
            );
        }
        _ => return Err("Use OUTLOOK_MODE=mock ou OUTLOOK_MODE=real."),
    }
    Ok(())
}

fn mailbox(address: &str) -> Option<String> {
    let address = address.trim();
    let (local, domain) = address.split_once('@')?;
    let valid = address.len() <= 254
        && !local.is_empty()
        && !local.starts_with('.')
        && !local.ends_with('.')
        && !address.contains("..")
        && local
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b".!#$%&'*+-/=?^_`{|}~".contains(&c))
        && domain.split('.').count() >= 2
        && domain.split('.').all(|part| {
            !part.is_empty()
                && !part.starts_with('-')
                && !part.ends_with('-')
                && part.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
        });
    valid.then(|| address.to_ascii_lowercase())
}

#[derive(sqlx::FromRow)]
struct Link {
    id: Uuid,
    provider: String,
    mailbox: String,
}

async fn linked(app: &App, session: &Session) -> ApiResult<Option<Link>> {
    let active = match mode().as_str() {
        "mock" => "mock",
        "real" if graph::Config::load().is_ok() => "graph",
        _ => return Ok(None),
    };
    let link: Option<Link> = sqlx::query_as(
        "SELECT id,provider,mailbox FROM outlook_links WHERE session_hash=$1 AND provider=$2",
    )
    .bind(&session.hash)
    .bind(active)
    .fetch_optional(&app.db)
    .await?;
    if let Some(link) = &link
        && active == "graph"
        && graph::Config::load()?.mailbox() != link.mailbox
    {
        return Ok(None);
    }
    Ok(link)
}

async fn status(
    State(app): State<App>,
    Extension(session): Extension<Session>,
) -> ApiResult<Json<Value>> {
    let linked = linked(&app, &session).await?;
    Ok(Json(json!({
        "mode":mode(),
        "available":mode()=="mock" || (mode()=="real" && graph::Config::load().is_ok()),
        "mailbox":linked.as_ref().map(|link| &link.mailbox),
        "connected":linked.is_some()
    })))
}

async fn connect(
    State(app): State<App>,
    Extension(session): Extension<Session>,
) -> ApiResult<Json<Value>> {
    if mode() == "mock" {
        let mailbox = format!("{}@outlook.exemplo.test", session.user.username);
        sqlx::query(
            "INSERT INTO outlook_links(id,session_hash,provider,mailbox) VALUES($1,$2,'mock',$3)
            ON CONFLICT(session_hash) DO NOTHING",
        )
        .bind(Uuid::new_v4())
        .bind(&session.hash)
        .bind(mailbox)
        .execute(&app.db)
        .await?;
        return Ok(Json(json!({"connected":true})));
    }
    if mode() != "real" {
        return Err(ApiError(
            StatusCode::SERVICE_UNAVAILABLE,
            "O vínculo de Outlook está desativado.",
        ));
    }
    let settings = graph::Config::load()?;
    let state = URL_SAFE_NO_PAD.encode(graph::random()?);
    let verifier = URL_SAFE_NO_PAD.encode(graph::random()?);
    let url = settings.authorize(&state, &verifier)?;
    let mut tx = app.db.begin().await?;
    sqlx::query("DELETE FROM outlook_oauth_states WHERE session_hash=$1 OR expires_at<now()")
        .bind(&session.hash)
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO outlook_oauth_states(state_hash,session_hash,verifier) VALUES($1,$2,$3)",
    )
    .bind(Sha256::digest(state.as_bytes()).as_slice())
    .bind(&session.hash)
    .bind(verifier)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Json(json!({"authorize_url":url.as_str()})))
}

#[derive(Deserialize)]
struct Callback {
    code: Option<String>,
    state: Option<String>,
    error: Option<String>,
}

async fn callback(
    State(app): State<App>,
    Extension(session): Extension<Session>,
    Query(input): Query<Callback>,
) -> Response {
    let result = finish_link(&app, &session, input).await;
    let destination = match result {
        Ok(()) => "/#/vinculos/conectado",
        Err(error) if error.0 == StatusCode::UNAUTHORIZED => "/#/vinculos/cancelado",
        Err(error) if error.0 == StatusCode::FORBIDDEN => "/#/vinculos/conta-incorreta",
        Err(error) => {
            tracing::warn!(status = error.0.as_u16(), "vínculo Outlook não concluído");
            "/#/vinculos/erro"
        }
    };
    (
        [(header::REFERRER_POLICY, "no-referrer")],
        Redirect::to(destination),
    )
        .into_response()
}

async fn finish_link(app: &App, session: &Session, input: Callback) -> ApiResult<()> {
    if mode() != "real" {
        return Err(DISCONNECTED);
    }
    let settings = graph::Config::load()?;
    let state = input.state.filter(|s| s.len() == 43).ok_or(DISCONNECTED)?;
    let hash = Sha256::digest(state.as_bytes());
    let verifier: String = sqlx::query_scalar(
        "UPDATE outlook_oauth_states SET used=true
         WHERE state_hash=$1 AND session_hash=$2 AND NOT used AND expires_at>now() RETURNING verifier",
    ).bind(hash.as_slice()).bind(&session.hash).fetch_optional(&app.db).await?.ok_or(DISCONNECTED)?;
    if input.error.as_deref() == Some("access_denied") {
        return Err(ApiError(
            StatusCode::UNAUTHORIZED,
            "Autorização do Outlook cancelada.",
        ));
    }
    let code = input
        .code
        .filter(|code| !code.is_empty() && code.len() < 8192)
        .ok_or(DISCONNECTED)?;
    let token = settings.complete(app, &code, &verifier).await?;
    let id = Uuid::new_v4();
    let credentials = graph::seal("graph", id, &token)?;
    let mut tx = app.db.begin().await?;
    let pending = sqlx::query("DELETE FROM outlook_oauth_states WHERE state_hash=$1 AND session_hash=$2 AND expires_at>now()")
        .bind(hash.as_slice()).bind(&session.hash).execute(&mut *tx).await?;
    if pending.rows_affected() != 1 {
        return Err(DISCONNECTED);
    }
    sqlx::query("DELETE FROM outlook_links WHERE session_hash=$1")
        .bind(&session.hash)
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO outlook_links(id,session_hash,provider,mailbox,credentials) VALUES($1,$2,'graph',$3,$4)")
        .bind(id).bind(&session.hash).bind(settings.mailbox()).bind(credentials).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}

async fn disconnect(
    State(app): State<App>,
    Extension(session): Extension<Session>,
) -> ApiResult<StatusCode> {
    let mut tx = app.db.begin().await?;
    sqlx::query("DELETE FROM outlook_oauth_states WHERE session_hash=$1")
        .bind(&session.hash)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM outlook_links WHERE session_hash=$1")
        .bind(&session.hash)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Clone, Serialize)]
struct Message {
    id: String,
    subject: String,
    from: String,
    sender_name: String,
    recipients: Vec<String>,
    reply_to: Vec<String>,
    received_at: String,
    read: bool,
    body: String,
}

fn mock_inbox(session: &Session, link: &Link) -> Vec<Message> {
    [
        (
            "ana@cliente.exemplo.test",
            "Prazo da planilha",
            "Olá! Você consegue encaminhar a planilha até amanhã?",
        ),
        (
            "pedro@cliente.exemplo.test",
            "Confirmação de pedido",
            "Pode confirmar se recebeu nosso pedido de teste?",
        ),
    ]
    .into_iter()
    .enumerate()
    .map(|(index, (from, subject, body))| Message {
        id: format!("demo-{}-{index}", session.user.id),
        from: from.into(),
        sender_name: if index == 0 { "Ana" } else { "Pedro" }.into(),
        subject: subject.into(),
        body: body.into(),
        recipients: vec![link.mailbox.clone()],
        reply_to: vec![],
        received_at: Utc::now().to_rfc3339(),
        read: false,
    })
    .collect()
}

async fn messages(
    app: &App,
    session: &Session,
    link: &Link,
    sent: bool,
    unread: bool,
    limit: u8,
) -> ApiResult<Vec<Message>> {
    if link.provider == "graph" {
        return graph::messages(app, link, sent, unread, limit).await;
    }
    if !sent {
        return Ok(mock_inbox(session, link)
            .into_iter()
            .take(usize::from(limit))
            .collect());
    }
    let values: Vec<(Uuid, String, String, String, chrono::DateTime<Utc>)> =
        sqlx::query_as("SELECT id,recipient,subject,body,sent_at FROM outlook_mock_sent WHERE user_id=$1 ORDER BY sent_at DESC LIMIT $2")
            .bind(session.user.id).bind(i64::from(limit)).fetch_all(&app.db).await?;
    Ok(values
        .into_iter()
        .map(|(id, recipient, subject, body, date)| Message {
            id: id.to_string(),
            from: link.mailbox.clone(),
            sender_name: String::new(),
            subject,
            body,
            recipients: vec![recipient],
            reply_to: vec![],
            received_at: date.to_rfc3339(),
            read: true,
        })
        .collect())
}

async fn read(app: &App, session: &Session, link: &Link, id: &str) -> ApiResult<Message> {
    if id.is_empty() || id.len() > 1800 || matches!(id, "." | "..") {
        return Err(bad("Selecione um e-mail válido."));
    }
    if link.provider == "graph" {
        return graph::read(app, link, id).await;
    }
    if let Some(message) = mock_inbox(session, link)
        .into_iter()
        .find(|message| message.id == id)
    {
        return Ok(message);
    }
    let sent_id = Uuid::parse_str(id).map_err(|_| missing())?;
    let (recipient, subject, body, date): (String, String, String, chrono::DateTime<Utc>) =
        sqlx::query_as("SELECT recipient,subject,body,sent_at FROM outlook_mock_sent WHERE id=$1 AND user_id=$2")
            .bind(sent_id).bind(session.user.id).fetch_optional(&app.db).await?.ok_or_else(missing)?;
    Ok(Message {
        id: id.into(),
        from: link.mailbox.clone(),
        sender_name: String::new(),
        subject,
        body,
        recipients: vec![recipient],
        reply_to: vec![],
        received_at: date.to_rfc3339(),
        read: true,
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ChatAction {
    pub kind: String,
    pub message_id: Option<String>,
    pub to: Option<String>,
    pub subject: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ChatReference {
    #[serde(default)]
    listed: Vec<MailReference>,
    selected_id: Option<String>,
    pending: Option<Pending>,
    draft_id: Option<Uuid>,
}

#[derive(Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Pending {
    Reply { message_id: String },
    Choose { request: String },
    Compose { fields: MailFields },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MailReference {
    id: String,
    subject: String,
    from: String,
    sender_name: String,
}

#[derive(Default, Deserialize, Serialize)]
pub(crate) struct MailFields {
    to: Option<String>,
    subject: Option<String>,
    body: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct SendDraft {
    recipients: Vec<String>,
    subject: String,
    reply_to: Option<String>,
    #[serde(default)]
    body: Option<String>,
}

fn compose_intent(words: &str) -> bool {
    static COMPOSE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"\b(?:responda|responder|redija|redigir|rascunh[eo]|envie|enviar|escreva|escrever|mande|mandar|prepare|preparar)\b").unwrap()
    });
    COMPOSE.is_match(words)
}

fn reply_intent(words: &str) -> bool {
    static REPLY: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"\b(?:responda|responde|responder)\b").unwrap()
    });
    REPLY.is_match(words)
}

fn reply_parts(text: &str) -> (&str, Option<&str>) {
    static QUOTED: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r#"(?is)\b(?:com(?:\s+um(?:a)?(?:\s+(?:simples|breve|curt[oa]))?)?|dizendo|escrevendo)\s+(?:"([^"]+)"|“([^”]+)”|'([^']+)')\s*[.?!]*$"#).unwrap()
    });
    if let Some(quoted) = QUOTED.captures(text) {
        let prefix = &text[..quoted.get(0).unwrap().start()];
        return (
            prefix,
            (1..=3)
                .find_map(|index| quoted.get(index))
                .map(|body| body.as_str().trim()),
        );
    }
    if let Some((command, body)) = text.split_once(':')
        && reply_intent(&command.to_lowercase())
        && !body.trim().is_empty()
    {
        return (command, Some(body.trim()));
    }
    (text, None)
}

impl ChatReference {
    fn reply_position(request: &str) -> Option<usize> {
        static INDEX: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
            regex::Regex::new(
                r"\b(?:e[- ]?mail|mensagem)\s+(?:n[º°.]?\s*)?([0-9]{1,2})\b|\b([0-9]{1,2})[ºª°]",
            )
            .unwrap()
        });
        let (target, _) = reply_parts(request);
        let lower = target.to_lowercase();
        let words = target_phrase(&lower);
        let ordinal = words.split(|c: char| !c.is_alphabetic()).find_map(|word| {
            [
                "primeir", "segund", "terceir", "quart", "quint", "sext", "sétim", "oitav", "non",
                "décim",
            ]
            .iter()
            .position(|stem| {
                word.strip_prefix(*stem)
                    .is_some_and(|suffix| matches!(suffix, "o" | "a"))
            })
        });
        ordinal.or_else(|| {
            INDEX
                .captures(words)
                .and_then(|captures| captures.get(1).or_else(|| captures.get(2)))
                .and_then(|number| number.as_str().parse::<usize>().ok())
                .map(|position| position.checked_sub(1).unwrap_or(20))
        })
    }

    fn default_target(&self) -> Option<String> {
        self.selected_id
            .clone()
            .or_else(|| match self.listed.as_slice() {
                [only] => Some(only.id.clone()),
                _ => None,
            })
    }
}

fn target_phrase(words: &str) -> &str {
    [
        " dizendo ",
        " informando ",
        " avisando ",
        " confirmando ",
        " agradecendo ",
        " pedindo ",
        " com um simples ",
        " com uma mensagem ",
    ]
    .iter()
    .filter_map(|term| words.find(term))
    .min()
    .map_or(words, |end| &words[..end])
}

fn same_phrase(value: &str, words: &str) -> bool {
    let normal = |text: &str| {
        text.split(|c: char| !c.is_alphanumeric())
            .filter(|part| !part.is_empty())
            .map(str::to_lowercase)
            .collect::<Vec<_>>()
            .join(" ")
    };
    let needle = normal(words);
    !needle.is_empty() && format!(" {} ", normal(value)).contains(&format!(" {needle} "))
}

fn trailing_quote(text: &str) -> Option<&str> {
    let trimmed = text.trim_end_matches([' ', '?', '!', '.']);
    [('"', '"'), ('“', '”'), ('\'', '\'')]
        .into_iter()
        .find_map(|(open, close)| {
            let (prefix, literal) = trimmed.strip_suffix(close)?.rsplit_once(open)?;
            (!prefix.trim().is_empty() && !literal.trim().is_empty()).then(|| literal.trim())
        })
}

fn email_addresses(text: &str) -> impl Iterator<Item = String> + '_ {
    text.split(|c: char| c.is_whitespace() || ['<', '>', '"', ',', ';', ':', '(', ')'].contains(&c))
        .filter_map(|part| mailbox(part.trim_end_matches(['.', '?', '!'])))
}

async fn draft_fields(
    app: &App,
    area: &str,
    text: &str,
    previous: MailFields,
) -> ApiResult<MailFields> {
    let explicit: Vec<String> = email_addresses(text).collect();
    let previous_to = previous.to.clone();
    let mut proposal = if app.llm_mode == "real" {
        llm::outlook_fields(app, area, text, &previous).await?
    } else {
        let subject = text.split_once("assunto ").and_then(|(_, part)| {
            let quote = part.chars().next()?;
            matches!(quote, '"' | '“')
                .then(|| part[quote.len_utf8()..].split(['"', '”']).next())
                .flatten()
        });
        MailFields {
            to: explicit.first().cloned().or(previous.to),
            subject: subject.map(str::to_owned).or(previous.subject),
            body: trailing_quote(text).map(str::to_owned).or(previous.body),
        }
    };
    proposal.to = proposal
        .to
        .as_deref()
        .and_then(mailbox)
        .filter(|address| previous_to.as_ref() == Some(address) || explicit.contains(address));
    proposal.subject = proposal
        .subject
        .map(|subject| subject.trim().to_owned())
        .filter(|subject| {
            !subject.is_empty() && subject.chars().count() <= 180 && !subject.contains(['\r', '\n'])
        });
    proposal.body = proposal
        .body
        .map(|body| body.trim().to_owned())
        .filter(|body| !body.is_empty() && body.chars().count() <= 5000);
    Ok(proposal)
}

async fn revise_preview(
    app: &App,
    session: &Session,
    link: &Link,
    id: Uuid,
    text: &str,
) -> ApiResult<Value> {
    let payload: Vec<u8> = sqlx::query_scalar("SELECT payload FROM outlook_drafts WHERE id=$1 AND link_id=$2 AND state='ready' AND expires_at>now()")
        .bind(id).bind(link.id).fetch_optional(&app.db).await?.ok_or(PREVIEW_UNAVAILABLE)?;
    let mut draft: SendDraft = graph::open(&link.provider, id, &payload)?;
    if draft.reply_to.is_some()
        && ["assunto", "destinatário", "destinatario"]
            .iter()
            .any(|word| text.to_lowercase().contains(word))
    {
        return Err(bad(
            "O assunto e os destinatários da resposta vêm do e-mail original. Peça um novo e-mail para definir outros.",
        ));
    }
    let prior = MailFields {
        to: draft.recipients.first().cloned(),
        subject: Some(draft.subject.clone()),
        body: draft.body.clone(),
    };
    if let Some(body) = trailing_quote(text).filter(|_| {
        !text.to_lowercase().contains("assunto") && email_addresses(text).next().is_none()
    }) {
        draft.body = Some(body.to_owned());
    } else {
        let fields = draft_fields(app, &session.user.area, text, prior).await?;
        if draft.reply_to.is_none() {
            if let Some(to) = fields.to {
                draft.recipients = vec![to];
            }
            if let Some(subject) = fields.subject {
                draft.subject = subject;
            }
        }
        draft.body = fields.body.or(draft.body);
    }
    save_preview(app, link, draft, Some(id)).await
}

async fn prepare(
    app: &App,
    session: &Session,
    link: &Link,
    text: &str,
    action: ChatAction,
) -> ApiResult<Value> {
    if text.trim().is_empty() || text.chars().count() > 5000 {
        return Err(bad("Use uma mensagem de 1 a 5000 caracteres."));
    }
    let new_message = action.to.is_some();
    let (mut draft, source) = if let Some(address) = action.to {
        let address = mailbox(&address).ok_or(bad("Informe um destinatário válido."))?;
        let subject = action.subject.unwrap_or_default().trim().to_owned();
        if subject.is_empty() || subject.chars().count() > 180 || subject.contains(['\r', '\n']) {
            return Err(bad("Informe um assunto com até 180 caracteres."));
        }
        (
            SendDraft {
                recipients: vec![address],
                subject,
                reply_to: None,
                body: None,
            },
            None,
        )
    } else {
        let id = action
            .message_id
            .ok_or(bad("Selecione o e-mail ao qual deseja responder."))?;
        let original = read(app, session, link, &id).await?;
        let recipients = if original.reply_to.is_empty() {
            vec![original.from.clone()]
        } else {
            original.reply_to.clone()
        };
        if recipients.iter().any(String::is_empty) {
            return Err(bad(
                "O e-mail selecionado não informa destinatário para a resposta.",
            ));
        }
        let subject = if original.subject.to_ascii_lowercase().starts_with("re:") {
            original.subject.clone()
        } else {
            format!("Re: {}", original.subject)
        };
        (
            SendDraft {
                recipients,
                subject,
                reply_to: Some(id),
                body: None,
            },
            Some(original),
        )
    };
    let literal = (!new_message)
        .then(|| reply_parts(text).1)
        .flatten()
        .filter(|body| !body.is_empty());
    let body = match literal {
        Some(content) => content.to_owned(),
        None if new_message => text.to_owned(),
        None if app.llm_mode == "real" => {
            llm::outlook_text(
                app,
                &session.user.area,
                text,
                json!(source.map(|message| message.model_context())),
                true,
            )
            .await?
        }
        None => text.to_owned(),
    };
    draft.body = Some(body);
    save_preview(app, link, draft, None).await
}

async fn save_preview(
    app: &App,
    link: &Link,
    draft: SendDraft,
    replaces: Option<Uuid>,
) -> ApiResult<Value> {
    let id = Uuid::new_v4();
    let mut tx = app.db.begin().await?;
    if let Some(previous) = replaces {
        let deleted = sqlx::query("DELETE FROM outlook_drafts WHERE id=$1 AND link_id=$2 AND state='ready' AND expires_at>now()")
            .bind(previous).bind(link.id).execute(&mut *tx).await?;
        if deleted.rows_affected() != 1 {
            return Err(PREVIEW_UNAVAILABLE);
        }
    }
    sqlx::query("DELETE FROM outlook_drafts WHERE link_id=$1 AND expires_at<now()")
        .bind(link.id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO outlook_drafts(id,link_id,payload) VALUES($1,$2,$3)")
        .bind(id)
        .bind(link.id)
        .bind(graph::seal(&link.provider, id, &draft)?)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(
        json!({"draft":{"id":id,"from":link.mailbox,"to":draft.recipients,"subject":draft.subject,"body":draft.body,"reply":draft.reply_to.is_some(),"replaces":replaces}}),
    )
}

const PREVIEW_UNAVAILABLE: ApiError = ApiError(
    StatusCode::CONFLICT,
    "A prévia expirou, foi revisada ou já foi processada. Confira Itens enviados.",
);

impl Message {
    fn model_context(&self) -> Value {
        json!({"subject":self.subject,"from":self.from,"body":self.body})
    }
}

fn search_request(request: &str) -> Option<mcp::Search> {
    use mcp::{Search, SearchField};
    static SENDER: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"(?i)\b(?:e[- ]?mail|mensagem)\s+d(?:e|a|o)\s+(.+)$").unwrap()
    });
    static SUBJECT: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"(?i)\b(?:assunto|título|titulo)\s*:?\s+(.+)$").unwrap()
    });
    let (request, _) = reply_parts(request);
    let head = target_phrase(request).trim_end_matches([' ', '?', '!']);
    let clean = |term: &str| {
        term.trim()
            .trim_matches(['"', '“', '”', '\''])
            .trim()
            .to_owned()
    };
    if let Some(subject) = SUBJECT.captures(head).and_then(|parts| parts.get(1)) {
        return Some(Search {
            field: SearchField::Subject,
            query: clean(subject.as_str()),
        });
    }
    if let Some(sender) = SENDER.captures(head).and_then(|parts| parts.get(1)) {
        return Some(Search {
            field: SearchField::From,
            query: clean(sender.as_str()),
        });
    }
    trailing_quote(head).map(|query| Search {
        field: SearchField::Subject,
        query: query.into(),
    })
}

impl ChatReference {
    fn matches(&self, query: &mcp::Search) -> Vec<&MailReference> {
        self.listed
            .iter()
            .take(20)
            .filter(|mail| match query.field {
                mcp::SearchField::From => {
                    same_phrase(&mail.from, &query.query)
                        || same_phrase(&mail.sender_name, &query.query)
                }
                mcp::SearchField::Subject => same_phrase(&mail.subject, &query.query),
            })
            .collect()
    }
}

fn revision_intent(words: &str) -> bool {
    [
        "troqu",
        "mude",
        "altere",
        "ajust",
        "corrij",
        "edite",
        "refaç",
        "reescrev",
        "deixe",
        "acrescent",
        "inclua",
        "adicione",
        "mais curto",
        "mais formal",
    ]
    .iter()
    .any(|term| words.contains(term))
}

pub(crate) fn matches_chat(text: &str, reference: Option<&ChatReference>) -> bool {
    static MAILBOX: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"\b(?:e[- ]?mails|outlook|hotmail|caixa de (?:entrada|correio)|itens enviados|mensagens não lidas)\b|\b(?:enviar|envie|responder|responda|escreva|escrever|mandar|mande|redija|rascunho|último|ultimo|meu)\b.*\be[- ]?mail\b").unwrap()
    });
    let words = text.to_lowercase();
    let answer_to_pending = ![
        "quantas ",
        "quantos ",
        "consulte ",
        "qual o total ",
        "liste os ",
    ]
    .iter()
    .any(|start| words.starts_with(start));
    !crate::chat::development_intent(&words)
        && (MAILBOX.is_match(&words)
            || reference.is_some_and(|reference| {
                reply_intent(&words)
                    || (reference.pending.is_some() && answer_to_pending)
                    || (reference.draft_id.is_some() && revision_intent(&words))
            }))
}

enum ChatPlan {
    Call(mcp::Call),
    Reply { text: &'static str, outlook: Value },
}

fn reply_plan(message_id: String, text: &str, filling_body: bool) -> ChatPlan {
    let (target, literal) = reply_parts(text);
    let words = target.to_lowercase();
    let has_instruction = literal.is_some()
        || target_phrase(&words) != words
        || (words.contains(" com ") && !words.contains(" com assunto"));
    if !filling_body && !has_instruction {
        return ChatPlan::Reply {
            text: "O que você quer dizer na resposta?",
            outlook: json!({"pending":Pending::Reply { message_id }}),
        };
    }
    let text = if filling_body && !reply_intent(&words) {
        format!("Responda com: {text}")
    } else {
        text.into()
    };
    ChatPlan::Call(mcp::Call::Prepare {
        text,
        action: ChatAction {
            kind: "prepare".into(),
            message_id: Some(message_id),
            to: None,
            subject: None,
        },
    })
}

async fn resolve_reply(
    app: &App,
    session: &Session,
    text: &str,
    reference: &ChatReference,
) -> ApiResult<ChatPlan> {
    let (header, _) = reply_parts(text);
    let query = search_request(header);
    if query.is_none()
        && let Some(position) = ChatReference::reply_position(header)
    {
        return Ok(match reference.listed.get(position) {
            Some(mail) => reply_plan(mail.id.clone(), text, false),
            None => ChatPlan::Reply {
                text: "Essa posição não está na lista. Peça os e-mails recentes e escolha um dos resultados.",
                outlook: json!({}),
            },
        });
    }
    let listed = if let Some(query) = &query {
        reference.matches(query)
    } else {
        reference
            .listed
            .iter()
            .take(20)
            .filter(|mail| same_phrase(header, &mail.subject))
            .collect()
    };
    match listed.as_slice() {
        [mail] => return Ok(reply_plan(mail.id.clone(), text, false)),
        [] => {}
        _ => {
            return Ok(ChatPlan::Reply {
                text: "Encontrei mais de um e-mail que corresponde ao pedido. Informe a posição ou copie o assunto exato.",
                outlook: json!({"pending":Pending::Choose { request:text.into() }}),
            });
        }
    }
    if let Some(query) = query {
        let mcp::ResultData::Messages(found) =
            mcp::call(app, session, mcp::Call::Search(query)).await?
        else {
            return Err(unavailable());
        };
        return Ok(match found.as_slice() {
            [mail] => reply_plan(mail.id.clone(), text, false),
            [] => ChatPlan::Reply {
                text: "Não encontrei um e-mail com esse assunto ou remetente. Você pode pedir os mais recentes para conferir.",
                outlook: json!({}),
            },
            _ => ChatPlan::Reply {
                text: "Encontrei mais de um e-mail. Qual posição da lista você quer responder?",
                outlook: json!({"messages":found,"pending":Pending::Choose { request:text.into() }}),
            },
        });
    }
    Ok(match reference.default_target() {
        Some(id) => reply_plan(id, text, false),
        None => ChatPlan::Reply {
            text: "A qual e-mail você quer responder? Diga a posição na lista, o título ou o remetente.",
            outlook: json!({}),
        },
    })
}

async fn compose_plan(
    app: &App,
    area: &str,
    text: &str,
    previous: MailFields,
) -> ApiResult<ChatPlan> {
    let fields = draft_fields(app, area, text, previous).await?;
    match (&fields.to, &fields.subject, &fields.body) {
        (Some(to), Some(subject), Some(body)) => Ok(ChatPlan::Call(mcp::Call::Prepare {
            text: body.clone(),
            action: ChatAction {
                kind: "prepare".into(),
                message_id: None,
                to: Some(to.clone()),
                subject: Some(subject.clone()),
            },
        })),
        (None, _, _) => Ok(ChatPlan::Reply {
            text: "Para qual endereço de e-mail devo preparar a mensagem?",
            outlook: json!({"pending":Pending::Compose { fields }}),
        }),
        (_, _, None) => Ok(ChatPlan::Reply {
            text: "O que você quer dizer no e-mail?",
            outlook: json!({"pending":Pending::Compose { fields }}),
        }),
        _ => Ok(ChatPlan::Reply {
            text: "Qual assunto você quer usar para o e-mail?",
            outlook: json!({"pending":Pending::Compose { fields }}),
        }),
    }
}

async fn plan_chat(
    app: &App,
    session: &Session,
    area: &str,
    text: &str,
    action: Option<ChatAction>,
    reference: Option<ChatReference>,
) -> ApiResult<ChatPlan> {
    use mcp::{Call, List, Revision};
    static COUNT: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"\b[0-9]{1,3}\b").unwrap());
    if let Some(action) = action {
        return Ok(ChatPlan::Call(match action.kind.as_str() {
            "read" => Call::Read(action.message_id.ok_or(bad("Selecione um e-mail."))?),
            "prepare" => Call::Prepare {
                text: text.into(),
                action,
            },
            _ => return Err(bad("Ação de Outlook inválida.")),
        }));
    }
    let words = text.to_lowercase();
    let listing = ["resum", "listar", "liste", "mostre", "consulte", "checar"]
        .iter()
        .any(|term| words.contains(term))
        && matches_chat(text, None);
    let mut reference = reference.unwrap_or(ChatReference {
        listed: vec![],
        selected_id: None,
        pending: None,
        draft_id: None,
    });
    if let Some(draft_id) = reference.draft_id
        && revision_intent(&words)
    {
        return Ok(ChatPlan::Call(Call::Revise(Revision {
            draft_id,
            text: text.into(),
        })));
    }
    if let Some(pending) = reference.pending.take() {
        match pending {
            Pending::Reply { message_id }
                if !listing
                    && search_request(text).is_none()
                    && ChatReference::reply_position(text).is_none() =>
            {
                return Ok(reply_plan(message_id, text, true));
            }
            Pending::Choose { request } => {
                let matches = reference
                    .listed
                    .iter()
                    .filter(|mail| same_phrase(&mail.subject, text))
                    .collect::<Vec<_>>();
                let chosen = ChatReference::reply_position(text)
                    .and_then(|index| reference.listed.get(index))
                    .or(match matches.as_slice() {
                        [only] => Some(*only),
                        _ => None,
                    });
                if let Some(mail) = chosen {
                    return Ok(reply_plan(mail.id.clone(), &request, false));
                }
                if !matches_chat(text, None) {
                    return Ok(ChatPlan::Reply {
                        text: "Qual posição ou assunto da lista você quer responder?",
                        outlook: json!({"pending":Pending::Choose { request }}),
                    });
                }
            }
            Pending::Compose { fields } if !listing && !reply_intent(&words) => {
                return compose_plan(app, area, text, fields).await;
            }
            _ => {}
        }
    }
    if !words.contains("resum") {
        if reply_intent(&words) {
            return resolve_reply(app, session, text, &reference).await;
        }
        if compose_intent(&words) {
            return compose_plan(app, area, text, MailFields::default()).await;
        }
    }
    Ok(ChatPlan::Call(Call::List(List {
        limit: COUNT
            .find(&words)
            .and_then(|number| number.as_str().parse::<u16>().ok())
            .unwrap_or(5)
            .clamp(1, 20) as u8,
        sent: words.contains("enviados"),
        unread: words.contains("não lidos") || words.contains("nao lidos"),
    })))
}

pub(crate) async fn chat_turn(
    app: &App,
    session: &Session,
    area: &str,
    text: &str,
    action: Option<ChatAction>,
    reference: Option<ChatReference>,
    conversation: Option<Uuid>,
) -> ApiResult<Value> {
    use mcp::{Call, ResultData};
    let words = text.to_lowercase();
    let mut answer = json!({"source":"outlook","conversation_id":conversation,"private":true});
    if linked(app, session).await?.is_none() {
        answer["text"] = json!(DISCONNECTED.1);
        answer["outlook"] = json!({"link_required":true});
        return Ok(answer);
    }
    let operation = match plan_chat(app, session, area, text, action, reference).await? {
        ChatPlan::Call(call) => call,
        ChatPlan::Reply { text, outlook } => {
            answer["text"] = json!(text);
            answer["outlook"] = outlook;
            return Ok(answer);
        }
    };
    let sent = words.contains("enviados");
    let summary = words.contains("resum");
    let detail = matches!(operation, Call::Read(_));
    let data = match mcp::call(app, session, operation).await {
        Ok(data) => data,
        Err(error) if error.0 == StatusCode::CONFLICT => {
            answer["text"] = json!(error.1);
            if error.1 == DISCONNECTED.1 || linked(app, session).await?.is_none() {
                answer["outlook"] = json!({"link_required":true});
            }
            return Ok(answer);
        }
        Err(error) => return Err(error),
    };
    match data {
        ResultData::Draft(draft) => {
            answer["text"] = json!("Revise o e-mail abaixo antes de confirmar o envio.");
            answer["outlook"] = draft;
        }
        ResultData::Messages(messages) => {
            let result = if summary && !messages.is_empty() && app.llm_mode == "real" {
                let context = messages
                    .iter()
                    .map(Message::model_context)
                    .collect::<Vec<_>>();
                llm::outlook_text(app, area, text, json!(context), false).await?
            } else if messages.is_empty() {
                "Não encontrei e-mails nessa caixa com esse filtro.".into()
            } else if detail {
                "Aqui está o e-mail que você selecionou.".into()
            } else {
                format!(
                    "Encontrei {} e-mail(s) {} no seu Outlook.",
                    messages.len(),
                    if sent {
                        "enviado(s)"
                    } else {
                        "na caixa de entrada"
                    }
                )
            };
            answer["text"] = json!(result);
            answer["outlook"] = json!({"messages":messages,"detail":detail,"sent":sent});
        }
    }
    Ok(answer)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Outgoing {
    body: Option<String>,
}

async fn send(
    State(app): State<App>,
    Extension(session): Extension<Session>,
    Path(id): Path<Uuid>,
    Json(input): Json<Outgoing>,
) -> ApiResult<Json<Value>> {
    let link = linked(&app, &session).await?.ok_or(DISCONNECTED)?;
    let payload: Vec<u8> = sqlx::query_scalar(
        "UPDATE outlook_drafts SET state='sending'
         WHERE id=$1 AND link_id=$2 AND state='ready' AND expires_at>now() RETURNING payload",
    )
    .bind(id)
    .bind(link.id)
    .fetch_optional(&app.db)
    .await?
    .ok_or(PREVIEW_UNAVAILABLE)?;
    let result = async {
        let draft: SendDraft = graph::open(&link.provider,id,&payload)?;
        let body = draft.body.as_deref().or(input.body.as_deref()).unwrap_or_default().trim();
        if body.is_empty() || body.chars().count() > 5000 {
            return Err(bad("A mensagem precisa ter de 1 a 5000 caracteres."));
        }
        if link.provider == "graph" {
            let token = graph::sender(&app,&link).await?;
            graph::send(&app,&token,&draft,body).await
        } else {
            sqlx::query("INSERT INTO outlook_mock_sent(id,user_id,recipient,subject,body) VALUES($1,$2,$3,$4,$5)")
                .bind(id).bind(session.user.id).bind(draft.recipients.join(", ")).bind(draft.subject).bind(body)
                .execute(&app.db).await?;
            Ok(())
        }
    }.await;
    let status = match &result {
        Ok(()) => "accepted",
        Err(error) if error.0 == StatusCode::GATEWAY_TIMEOUT => "unknown",
        Err(_) => "failed",
    };
    let mut tx = app.db.begin().await?;
    sqlx::query("UPDATE outlook_drafts SET state=$2,payload=NULL WHERE id=$1")
        .bind(id)
        .bind(status)
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO portal_audit(user_id,action,area,detail) VALUES($1,'outlook.send',$2,$3)",
    )
    .bind(session.user.id)
    .bind(&session.user.area)
    .bind(json!({"id":id,"status":status,"provider":link.provider}))
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    result?;
    Ok(Json(json!({"status":"accepted","mode":mode()})))
}

async fn discard(
    State(app): State<App>,
    Extension(session): Extension<Session>,
    Path(id): Path<Uuid>,
) -> ApiResult<StatusCode> {
    let link = linked(&app, &session).await?.ok_or(DISCONNECTED)?;
    sqlx::query("DELETE FROM outlook_drafts WHERE id=$1 AND link_id=$2 AND state='ready'")
        .bind(id)
        .bind(link.id)
        .execute(&app.db)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chat_routes_mailbox_actions_without_capturing_erp_contacts_or_screen_requests() {
        assert!(matches_chat("Pode checar meus ultimos 5 emails?", None));
        assert!(matches_chat(
            "Gere um rascunho de e-mail para revisão",
            None
        ));
        assert!(matches_chat("Consulte meus últimos e-mails enviados", None));
        assert!(!matches_chat(
            "Qual é o e-mail do cliente cadastrado no ERP?",
            None
        ));
        assert!(!matches_chat(
            "Quero criar uma tela com os e-mails enviados",
            None
        ));
        assert!(!compose_intent("consulte meus últimos e-mails enviados"));
    }

    #[test]
    fn reply_references_do_not_treat_message_text_as_a_position() {
        let question = "Pode responder esse primeiro email com um simples “Recebido”?";
        assert_eq!(ChatReference::reply_position(question), Some(0));
        assert_eq!(reply_parts(question).1, Some("Recebido"));
        assert_eq!(
            ChatReference::reply_position("Responda o terceiro com \"Recebido da primeira etapa\""),
            Some(2)
        );
        assert_eq!(
            ChatReference::reply_position("Responda dizendo que entregaremos no segundo semestre"),
            None
        );
        let sender = search_request("Responda o e-mail da Ana com \"Recebido\"").unwrap();
        assert!(matches!(sender.field, mcp::SearchField::From));
        assert_eq!(sender.query, "Ana");
        let subject =
            search_request("Responda ao e-mail \"Prazo da planilha\" com \"Recebido\"").unwrap();
        assert!(matches!(subject.field, mcp::SearchField::Subject));
        assert_eq!(subject.query, "Prazo da planilha");
    }
}
