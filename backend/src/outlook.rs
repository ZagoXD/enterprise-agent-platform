mod graph;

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
        .route("/api/outlook/assistant", post(assistant))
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
) -> ApiResult<Vec<Message>> {
    if link.provider == "graph" {
        return graph::messages(app, link, sent, unread).await;
    }
    if !sent {
        return Ok(mock_inbox(session, link));
    }
    let values: Vec<(Uuid, String, String, String, chrono::DateTime<Utc>)> =
        sqlx::query_as("SELECT id,recipient,subject,body,sent_at FROM outlook_mock_sent WHERE user_id=$1 ORDER BY sent_at DESC LIMIT 8")
            .bind(session.user.id).fetch_all(&app.db).await?;
    Ok(values
        .into_iter()
        .map(|(id, recipient, subject, body, date)| Message {
            id: id.to_string(),
            from: link.mailbox.clone(),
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
    if id.is_empty() || id.len() > 1800 {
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
    messages(app, session, link, true, false)
        .await?
        .into_iter()
        .find(|message| message.id == id)
        .ok_or_else(missing)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Prompt {
    text: String,
    message_id: Option<String>,
    to: Option<String>,
    subject: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct SendDraft {
    recipients: Vec<String>,
    subject: String,
    reply_to: Option<String>,
}

fn compose_intent(words: &str) -> bool {
    ["respond", "redig", "rascunh", "envie", "escrev"]
        .iter()
        .any(|term| words.contains(term))
}

async fn assistant(
    State(app): State<App>,
    Extension(session): Extension<Session>,
    Json(input): Json<Prompt>,
) -> ApiResult<Json<Value>> {
    let text = input.text.trim();
    if text.is_empty() || text.chars().count() > 2500 {
        return Err(bad("Use uma mensagem de 1 a 2500 caracteres."));
    }
    let link = linked(&app, &session).await?.ok_or(DISCONNECTED)?;
    let words = text.to_lowercase();
    let new_message = input.to.is_some();
    if new_message || compose_intent(&words) {
        let (draft, source) = if let Some(address) = input.to {
            let address = mailbox(&address).ok_or(bad("Informe um destinatário válido."))?;
            let subject = input.subject.unwrap_or_default().trim().to_owned();
            if subject.is_empty() || subject.chars().count() > 180 || subject.contains(['\r', '\n'])
            {
                return Err(bad("Informe um assunto com até 180 caracteres."));
            }
            (
                SendDraft {
                    recipients: vec![address],
                    subject,
                    reply_to: None,
                },
                None,
            )
        } else {
            let id = input
                .message_id
                .ok_or(bad("Selecione o e-mail ao qual deseja responder."))?;
            let original = read(&app, &session, &link, &id).await?;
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
                },
                Some(original),
            )
        };
        let literal = text
            .split_once(':')
            .filter(|(command, _)| compose_intent(&command.to_lowercase()))
            .map(|(_, content)| content.trim())
            .filter(|content| !content.is_empty());
        let body = match literal {
            Some(content) => content.to_owned(),
            None if new_message => text.to_owned(),
            None if app.llm_mode == "real" => {
                llm::outlook_text(&app, &session.user.area, text, json!(source), true).await?
            }
            None => text.to_owned(),
        };
        let id = Uuid::new_v4();
        sqlx::query("DELETE FROM outlook_drafts WHERE link_id=$1 AND expires_at<now()")
            .bind(link.id)
            .execute(&app.db)
            .await?;
        sqlx::query("INSERT INTO outlook_drafts(id,link_id,payload) VALUES($1,$2,$3)")
            .bind(id)
            .bind(link.id)
            .bind(graph::seal(&link.provider, id, &draft)?)
            .execute(&app.db)
            .await?;
        return Ok(Json(
            json!({"draft":{"id":id,"from":link.mailbox,"to":draft.recipients,"subject":draft.subject,"body":body}}),
        ));
    }
    let selected = input.message_id.filter(|_| !words.contains("liste"));
    let source = match selected {
        Some(id) => vec![read(&app, &session, &link, &id).await?],
        None => {
            messages(
                &app,
                &session,
                &link,
                words.contains("enviados"),
                words.contains("não lidos") || words.contains("nao lidos"),
            )
            .await?
        }
    };
    let output = if words.contains("resum") && !source.is_empty() && app.llm_mode == "real" {
        llm::outlook_text(&app, &session.user.area, text, json!(source), false).await?
    } else {
        String::new()
    };
    Ok(Json(json!({"text":output,"messages":source})))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Outgoing {
    body: String,
}

async fn send(
    State(app): State<App>,
    Extension(session): Extension<Session>,
    Path(id): Path<Uuid>,
    Json(input): Json<Outgoing>,
) -> ApiResult<Json<Value>> {
    let body = input.body.trim();
    if body.is_empty() || body.chars().count() > 5000 {
        return Err(bad("A mensagem precisa ter de 1 a 5000 caracteres."));
    }
    let link = linked(&app, &session).await?.ok_or(DISCONNECTED)?;
    let payload: Vec<u8> = sqlx::query_scalar(
        "UPDATE outlook_drafts SET state='sending'
         WHERE id=$1 AND link_id=$2 AND state='ready' AND expires_at>now() RETURNING payload",
    )
    .bind(id)
    .bind(link.id)
    .fetch_optional(&app.db)
    .await?
    .ok_or(ApiError(
        StatusCode::CONFLICT,
        "A prévia expirou ou já foi processada. Confira Itens Enviados.",
    ))?;
    let result = async {
        let draft: SendDraft = graph::open(&link.provider,id,&payload)?;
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
