use crate::{
    ApiError, ApiResult, App,
    auth::{Session, User},
    bad, forbidden, hub, knowledge, llm, memory_context, missing, outlook,
};
use axum::{
    Extension, Json, Router,
    extract::{Path, Query, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{
        IntoResponse, Response,
        sse::{Event, Sse},
    },
    routing::{get, post},
};
use chrono::Utc;
use chrono_tz::America::Sao_Paulo;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{convert::Infallible, time::Duration};
use uuid::Uuid;

pub fn routes() -> Router<App> {
    Router::new()
        .route("/api/chat", get(history).post(chat))
        .route("/api/erp/{tool}", post(erp))
}

#[derive(Deserialize)]
struct ChatQuery {
    area: String,
    conversation_id: Option<Uuid>,
    before: Option<i64>,
}

async fn history(
    State(app): State<App>,
    Extension(session): Extension<Session>,
    Query(query): Query<ChatQuery>,
) -> ApiResult<Json<Value>> {
    session.user.area(&query.area)?;
    let conversations: Vec<Value> = sqlx::query_scalar(
        "SELECT jsonb_build_object('id',id,'title',title,'project_id',project_id)
        FROM conversations WHERE user_id=$1 AND area=$2 ORDER BY touched_at DESC LIMIT 100",
    )
    .bind(session.user.id)
    .bind(&query.area)
    .fetch_all(&app.db)
    .await?;
    let id = query.conversation_id.or_else(|| {
        conversations
            .first()
            .and_then(|item| serde_json::from_value(item["id"].clone()).ok())
    });
    let mut messages = if let Some(id) = id {
        conversation(&app, &session.user, &query.area, id).await?;
        messages(&app, id, query.before).await?
    } else {
        vec![]
    };
    let has_older = messages.len() > 100;
    if has_older {
        messages.remove(0);
    }
    let project_id: Option<Uuid> = match id {
        Some(id) => sqlx::query_scalar(
            "SELECT project_id FROM conversations WHERE id=$1 AND user_id=$2 AND area=$3",
        )
        .bind(id)
        .bind(session.user.id)
        .bind(&query.area)
        .fetch_optional(&app.db)
        .await?
        .flatten(),
        None => None,
    };
    let checkpoint: Option<Value> = match id.filter(|_| query.before.is_none()) {
        Some(id) => {
            sqlx::query_scalar(
                "SELECT jsonb_build_object('through_id',p.through_id,'summary',p.summary)
            FROM chat_checkpoints p JOIN conversations c ON c.id=p.conversation_id
            WHERE c.id=$1 AND c.user_id=$2 AND c.area=$3",
            )
            .bind(id)
            .bind(session.user.id)
            .bind(&query.area)
            .fetch_optional(&app.db)
            .await?
        }
        None => None,
    };
    Ok(Json(
        json!({"conversations":conversations,"messages":messages,"conversation_id":id,"has_older":has_older,"project_id":project_id,"checkpoint":checkpoint}),
    ))
}

async fn conversation(app: &App, user: &User, area: &str, id: Uuid) -> ApiResult<Option<Value>> {
    let draft: Option<Value> = sqlx::query_scalar(
        "SELECT current_draft FROM conversations WHERE id=$1 AND user_id=$2 AND area=$3",
    )
    .bind(id)
    .bind(user.id)
    .bind(area)
    .fetch_optional(&app.db)
    .await?
    .ok_or_else(missing)?;
    Ok(draft)
}

async fn messages(app: &App, id: Uuid, before: Option<i64>) -> ApiResult<Vec<Value>> {
    Ok(sqlx::query_scalar("SELECT jsonb_build_object('id',id,'role',role,'text',text,'date',created_at) || metadata
        FROM (SELECT * FROM messages WHERE conversation_id=$1 AND ($2::bigint IS NULL OR id<$2) ORDER BY id DESC LIMIT 101) recent ORDER BY id")
        .bind(id).bind(before).fetch_all(&app.db).await?)
}

#[derive(Deserialize)]
struct ChatInput {
    area: String,
    text: String,
    conversation_id: Option<Uuid>,
    proposal_id: Option<Uuid>,
    proposal_revision: Option<i32>,
    project_id: Option<Uuid>,
    outlook: Option<outlook::ChatAction>,
    outlook_reference: Option<outlook::ChatReference>,
    #[serde(default)]
    temporary: bool,
    #[serde(default)]
    temporary_history: Vec<TemporaryMessage>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TemporaryMessage {
    role: String,
    text: String,
}

async fn chat(
    State(app): State<App>,
    Extension(session): Extension<Session>,
    headers: HeaderMap,
    Json(input): Json<ChatInput>,
) -> ApiResult<Response> {
    session.user.area(&input.area)?;
    if input.text.trim().is_empty() || input.text.chars().count() > 2500 {
        return Err(bad("Use uma mensagem de 1 a 2500 caracteres."));
    }
    if input.temporary
        && (input.conversation_id.is_some()
            || input.project_id.is_some()
            || input.proposal_id.is_some()
            || input.proposal_revision.is_some()
            || input.temporary_history.len() > memory_context::RECENT_MESSAGES as usize
            || input
                .temporary_history
                .iter()
                .any(|item| !matches!(item.role.as_str(), "user" | "assistant")))
    {
        return Err(bad("Chat temporário aceita apenas mensagens desta sessão."));
    }
    if headers
        .get("accept")
        .and_then(|header| header.to_str().ok())
        .is_some_and(|accept| accept.contains("text/event-stream"))
    {
        let stream = async_stream::stream! {
            let (sender,mut receiver)=tokio::sync::mpsc::channel(32);
            let pending=reply(&app,&session,input,Some(&sender));
            tokio::pin!(pending);
            let mut streamed=false;
            let data=loop{
                tokio::select! {
                    Some(delta)=receiver.recv()=>{
                        streamed=true;
                        yield Ok::<_,Infallible>(Event::default().event("delta").data(json!({"text":delta}).to_string()));
                    }
                    data=&mut pending=>break data,
                }
            };
            while let Ok(delta)=receiver.try_recv(){
                streamed=true;
                yield Ok(Event::default().event("delta").data(json!({"text":delta}).to_string()));
            }
            match data {
                Ok(data) => {
                    if !streamed {
                        for chunk in data["text"].as_str().unwrap_or("").split_inclusive(' ') {
                            yield Ok(Event::default().event("delta").data(json!({"text":chunk}).to_string()));
                        }
                    }
                    yield Ok(Event::default().event("result").data(data.to_string()));
                }
                Err(error) => yield Ok(Event::default().event("error").data(json!({"status":error.0.as_u16(),"message":error.1}).to_string())),
            }
        };
        let mut response = Sse::new(stream)
            .keep_alive(axum::response::sse::KeepAlive::default())
            .into_response();
        response.headers_mut().insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("text/event-stream; charset=utf-8"),
        );
        return Ok(response);
    }
    Ok(Json(reply(&app, &session, input, None).await?).into_response())
}

async fn reply(
    app: &App,
    session: &Session,
    input: ChatInput,
    deltas: Option<&tokio::sync::mpsc::Sender<String>>,
) -> ApiResult<Value> {
    let user = &session.user;
    let area = input.area.as_str();
    let text = input.text.trim();
    let words = text.to_lowercase();
    let normalized = words.trim_end_matches(['.', '!', ' ']);
    let blocked_development = !can_plan_development(user) && requests_development(normalized);
    if input.outlook.is_some() || outlook::matches_chat(text, input.outlook_reference.as_ref()) {
        if let Some(id) = input.conversation_id {
            conversation(app, user, area, id).await?;
        }
        return outlook::chat_turn(
            app,
            session,
            area,
            text,
            input.outlook,
            input.outlook_reference,
            input.conversation_id,
        )
        .await;
    }
    if input.temporary {
        let mut data = if blocked_development {
            json!({"text":DEVELOPMENT_DENIED})
        } else if app.llm_mode == "real" {
            let mut remaining = memory_context::RECENT_BYTES;
            let mut context = Vec::new();
            for message in input.temporary_history.into_iter().rev() {
                let Some(next) = remaining.checked_sub(message.text.len() + 32) else {
                    break;
                };
                remaining = next;
                context.push(json!({"role":message.role,"content":message.text}));
            }
            context.reverse();
            let mut result = llm::chat(
                app,
                user,
                area,
                llm::TurnContext::Temporary(context),
                text,
                deltas,
            )
            .await?;
            result["source"] = json!("openai");
            result
        } else if text.to_lowercase().contains("nota")
            && let Some((branch, from, to)) = invoice_intent(&text.to_lowercase())
        {
            let result = tool_call(
                app,
                user,
                area,
                "count_invoices",
                json!({"branch_id":branch,"date_from":from,"date_to":to}),
            )
            .await?;
            json!({"text":invoice_reply(&result),"tool":{"name":"count_invoices","data":result}})
        } else {
            json!({"text":"Você está em um chat temporário. Posso consultar o ERP com as permissões da sua área."})
        };
        data["conversation_id"] = Value::Null;
        return Ok(data);
    }
    let id = if let Some(id) = input.conversation_id {
        if input.project_id.is_some() {
            return Err(bad(
                "Use o seletor de projeto para mover uma conversa existente.",
            ));
        }
        conversation(app, user, area, id).await?;
        id
    } else {
        if let Some(project) = input.project_id {
            memory_context::check_project(&app.db, user.id, area, project).await?;
        }
        let id = Uuid::new_v4();
        sqlx::query(
            "INSERT INTO conversations(id,user_id,area,title,project_id) VALUES ($1,$2,$3,$4,$5)",
        )
        .bind(id)
        .bind(user.id)
        .bind(area)
        .bind(text.chars().take(70).collect::<String>())
        .bind(input.project_id)
        .execute(&app.db)
        .await?;
        id
    };
    let mut metadata = json!({});
    let answer;
    let mut next_draft = None;
    let mut review_spec = None;
    let mut reopen_discussion = false;
    if blocked_development {
        answer = DEVELOPMENT_DENIED.into();
    } else if let Some((reference, reason)) = fix_request(text) {
        let last_task: Option<String> = if reference.is_none() && reason.is_some() {
            last_task_code(&app.db, id).await?
        } else {
            None
        };
        if let (Some(reference), Some(reason)) = (reference.or(last_task.as_deref()), reason) {
            let task = hub::request_fix(&app.db, &user.actor(area), reference, reason)
                .await
                .map_err(|err| ApiError(err.0, err.1))?;
            let code = task["code"].as_str().unwrap_or(reference);
            let state = if task["dispatch_held"] == true {
                "A tarefa aguarda atribuição de TI ou Diretoria."
            } else {
                "A correção entrou na fila."
            };
            answer =
                format!("Tarefa {code} enviada para To fix. Registrei seu comentário. {state}");
            metadata["task"] = task;
        } else {
            answer = "Informe o código e o motivo. Por exemplo, “Coloque REV-23 em To fix: o total diverge do espelho”.".into();
        }
    } else if asks_task_status(normalized) {
        let reference = task_code(text);
        let last_task = if reference.is_none() {
            last_task_code(&app.db, id).await?
        } else {
            None
        };
        if let Some(reference) = reference.or(last_task.as_deref()) {
            match hub::chat_task_status(&app.db, &user.actor(area), reference).await {
                Ok((task, update)) => {
                    answer = update;
                    metadata["task"] = task;
                    metadata["source"] = json!("hub");
                }
                Err(err) if matches!(err.0, StatusCode::FORBIDDEN | StatusCode::NOT_FOUND) => {
                    answer = "Não encontrei essa tarefa no Development Hub da sua área.".into();
                }
                Err(err) => return Err(ApiError(err.0, err.1)),
            }
        } else {
            answer = "Qual é o código da tarefa no Development Hub? Por exemplo, REV-24.".into();
        }
    } else if confirms_proposal(normalized) {
        if let Some(draft) = conversation(app, user, area, id).await? {
            let draft_id = serde_json::from_value(draft["id"].clone())
                .map_err(|_| bad("Rascunho inválido."))?;
            let revision = serde_json::from_value(draft["revision"].clone())
                .map_err(|_| bad("Revisão inválida."))?;
            if (input.proposal_id.is_some() || input.proposal_revision.is_some())
                && (input.proposal_id != Some(draft_id)
                    || input.proposal_revision != Some(revision))
            {
                return Err(ApiError(
                    StatusCode::CONFLICT,
                    "A proposta mudou. Recarregue a conversa para conferir a revisão.",
                ));
            }
            if draft["spec"]["review_only"] == true {
                let execute = app.llm_mode == "real" && normalized != "enviar para ti";
                let actor = user.actor(area);
                let submitted = if execute {
                    hub::execute_review(&app.db, &actor, draft_id, revision).await
                } else {
                    hub::submit_review(&app.db, &actor, draft_id, revision).await
                };
                match submitted {
                    Ok(task) => {
                        let github = task["mode"] == "real";
                        metadata["task"] = task;
                        answer = if execute {
                            if github {
                                "Proposta aprovada e encaminhada para especificação técnica. Se o plano for aprovado, o Dev implementa com o espelho, o QA valida e o gateway acompanha o PR até o merge.".into()
                            } else {
                                "Proposta aprovada e encaminhada para especificação técnica. Se o plano for aprovado, o Dev implementa com o espelho e os checks validam a publicação local.".into()
                            }
                        } else {
                            "Proposta publicada no Backlog do Development Hub para triagem da TI."
                                .into()
                        };
                    }
                    Err(error) => {
                        return Err(ApiError(error.0, error.1));
                    }
                }
            } else {
                let nonce = serde_json::from_value(draft["nonce"].clone())
                    .map_err(|_| bad("Rascunho sem confirmação."))?;
                match hub::submit_draft(&app.db, &user.actor(area), draft_id, revision, nonce).await
                {
                    Ok(task) => {
                        metadata["task"] = task;
                        answer = "Solicitação confirmada. Acompanhe os agentes no Development Hub."
                            .into();
                    }
                    Err(_) => {
                        answer = "A revisão não pode ser enviada. Abra o cartão no Development Hub para conferir o estado atual.".into();
                    }
                }
            }
        } else {
            answer =
                "Qual proposta você quer aprovar? Podemos criar um rascunho neste chat primeiro."
                    .into();
        }
    } else if catalog_draft_requested(&app.llm_mode, normalized) {
        if let Some((title, description, kind)) = recipe(area, normalized) {
            let draft = hub::create_draft(&app.db, &user.actor(area), title, description, kind)
                .await
                .map_err(|_| {
                    ApiError(
                        StatusCode::CONFLICT,
                        "Não foi possível criar o rascunho neste setor.",
                    )
                })?;
            next_draft = Some(draft.clone());
            metadata["draft"] = draft;
            metadata["source"] = json!("catalog");
            answer = format!(
                "**{title}**\n\n{description}\n\nConfira a proposta e confirme para colocar a tarefa na fila."
            );
        } else {
            answer = "O catálogo de extensões disponíveis tem o dashboard de notas para Comercial e exportação de pedidos para Compras. Se a solicitação for outra, encaminhe os requisitos à TI.".into();
        }
    } else if words.starts_with("lembre que ") || words.starts_with("lembre-se que ") {
        if let Some(entry) = memory_context::learn(&app.db, user.id, area, id, text).await? {
            metadata["memory_candidate"] = entry;
            answer =
                "Registrei uma sugestão. Confirme em Memória para usá-la em outros chats.".into();
        } else {
            answer="Confira se a memória entre chats está ligada e se a preferência já existe. Use uma frase curta sobre sua forma de trabalhar, sem dados pessoais ou credenciais.".into();
        }
    } else if app.llm_mode == "real" {
        let mut data = llm::chat(
            app,
            user,
            area,
            llm::TurnContext::Conversation(id),
            text,
            deltas,
        )
        .await?;
        review_spec = data
            .as_object_mut()
            .and_then(|fields| fields.remove("review_spec"));
        reopen_discussion = review_spec.is_none() && development_intent(&words);
        if reopen_discussion {
            metadata["proposal_discussion"] = json!(true);
        }
        metadata["source"] = json!("openai");
        metadata["context_sources"] = data["context_sources"].clone();
        for field in ["model", "analysis", "planning", "query_sources"] {
            if let Some(value) = data.get(field) {
                metadata[field] = value.clone();
            }
        }
        answer = if review_spec.is_some() {
            "Salvei o rascunho no Development Hub para revisão. Você pode pedir ajustes aqui no chat.".into()
        } else {
            data["text"]
                .as_str()
                .unwrap_or("A resposta está indisponível.")
                .to_owned()
        };
        if let Some(tool) = data.get("tool") {
            metadata["tool"] = tool.clone();
        }
    } else if words.contains("nota")
        && ["quant", "emit", "total", "série", "serie"]
            .iter()
            .any(|word| words.contains(word))
    {
        if let Some((branch, date_from, date_to)) = invoice_intent(&words) {
            let data = tool_call(
                app,
                user,
                area,
                "count_invoices",
                json!({"branch_id":branch,"date_from":date_from,"date_to":date_to}),
            )
            .await?;
            answer = invoice_reply(&data);
            metadata["tool"] = json!({"name":"count_invoices","data":data});
        } else {
            answer = "Qual filial e período você deseja consultar? Por exemplo, filial 01 e hoje."
                .into();
        }
    } else {
        let retrieved = memory_context::retrieve(&app.db, user.id, area, id, text).await?;
        let preferences: Vec<_> = retrieved
            .context
            .iter()
            .filter_map(|item| item["body"].as_str())
            .collect();
        let project: Vec<_> = retrieved
            .evidence
            .iter()
            .filter(|source| source["kind"] == "project_chat")
            .filter_map(|source| source["title"].as_str())
            .collect();
        let docs = knowledge::documents(&app.db, area, "").await?;
        let description = docs
            .first()
            .and_then(|doc| doc["body"].as_str())
            .unwrap_or("Escolha uma consulta do catálogo.");
        answer = if !project.is_empty() {
            format!("Encontrei conversas neste projeto: {}.", project.join(", "))
        } else if preferences.is_empty() {
            format!(
                "{description}\n\nPosso consultar notas fiscais ou refinar uma solicitação disponível para a área."
            )
        } else {
            format!(
                "{description}\n\nPreferência confirmada para este setor: {}",
                preferences.join(" ")
            )
        };
        metadata["context_sources"] = json!(retrieved.evidence);
    }
    if metadata["memory_candidate"].is_null()
        && let Some(entry) = memory_context::learn(&app.db, user.id, area, id, text).await?
    {
        metadata["memory_candidate"] = entry;
    }
    let mut tx = app.db.begin().await?;
    if let Some(spec) = review_spec {
        let actor = user.actor(area);
        let draft = hub::create_review_draft(&mut tx, &actor, &spec)
            .await
            .map_err(|error| ApiError(error.0, error.1))?;
        next_draft = Some(draft.clone());
        metadata["draft"] = draft;
    }
    let stored = stored_metadata(&metadata);
    sqlx::query("INSERT INTO messages(conversation_id,role,text,metadata) VALUES ($1,'user',$2,'{}'),($1,'assistant',$3,$4)")
        .bind(id).bind(text).bind(&answer).bind(stored).execute(&mut *tx).await?;
    sqlx::query("UPDATE conversations SET touched_at=now(),current_draft=CASE WHEN $3 THEN NULL ELSE COALESCE($2,current_draft) END WHERE id=$1")
        .bind(id).bind(next_draft).bind(reopen_discussion).execute(&mut *tx).await?;
    memory_context::schedule(&mut tx, id).await?;
    tx.commit().await?;
    metadata["text"] = json!(answer);
    metadata["conversation_id"] = json!(id);
    Ok(metadata)
}

fn stored_metadata(metadata: &Value) -> Value {
    let mut stored = metadata.clone();
    if let Some(data) = stored
        .get_mut("tool")
        .and_then(|tool| tool.get_mut("data"))
        .and_then(Value::as_object_mut)
    {
        data.retain(|key, _| {
            matches!(
                key.as_str(),
                "source" | "as_of" | "filters" | "count" | "total_cents" | "truncated"
            )
        });
    }
    stored
}

const REQUEST_CATALOG_DRAFT: &str = "gerar rascunho do catálogo";
const DEVELOPMENT_DENIED: &str = "Você não tem permissão para criar ou alterar painéis e telas pelo chat. Um editor de área pode fazer esse pedido.";

pub(crate) fn can_plan_development(user: &User) -> bool {
    user.role == "keyuser"
}

fn requests_development(words: &str) -> bool {
    development_intent(words) || requests_draft(words) || confirms_proposal(words)
}

async fn last_task_code(
    pool: &sqlx::PgPool,
    conversation: Uuid,
) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar("SELECT metadata#>>'{task,code}' FROM messages WHERE conversation_id=$1 AND metadata#>>'{task,code}' IS NOT NULL ORDER BY id DESC LIMIT 1")
        .bind(conversation).fetch_optional(pool).await
}

fn task_code(text: &str) -> Option<&str> {
    text.split(|character: char| !character.is_ascii_alphanumeric() && character != '-')
        .find(|word| {
            word.split_once('-').is_some_and(|(prefix, code)| {
                ["REV", "COM", "CPS"]
                    .iter()
                    .any(|candidate| prefix.eq_ignore_ascii_case(candidate))
                    && !code.is_empty()
                    && code.bytes().all(|byte| byte.is_ascii_digit())
            })
        })
}

fn asks_task_status(words: &str) -> bool {
    let status = [
        "status",
        "andamento",
        "atualização",
        "atualizacao",
        "progresso",
        "como está",
        "como esta",
        "como ficou",
        "em que pé",
        "etapa",
        "terminou",
        "travou",
        "concluiu",
    ];
    let mentions_task = words.contains("tarefa")
        || words.contains("development hub")
        || task_code(words).is_some()
        || ["alguma atualização", "e ela", "ela "]
            .iter()
            .any(|start| words.starts_with(start));
    mentions_task && status.iter().any(|phrase| words.contains(phrase)) && !requests_draft(words)
}

fn fix_request(text: &str) -> Option<(Option<&str>, Option<&str>)> {
    let (command, reason) = [" porque ", " pois ", ":"]
        .into_iter()
        .filter_map(|delimiter| text.match_indices(delimiter).next())
        .min_by_key(|(index, _)| *index)
        .map_or((text, ""), |(index, delimiter)| {
            (&text[..index], &text[index + delimiter.len()..])
        });
    let lower = command.to_lowercase();
    if !lower.contains("to fix")
        || !["coloc", "mov", "jog", "mand", "envi", "pass", "to fix"]
            .iter()
            .any(|verb| {
                lower
                    .trim_start_matches("pode ")
                    .trim_start()
                    .starts_with(verb)
            })
    {
        return None;
    }
    let reference = task_code(command);
    Some((
        reference,
        (!reason.trim().is_empty()).then_some(reason.trim()),
    ))
}

pub fn requests_draft(text: &str) -> bool {
    let words = text.to_lowercase();
    let names = ["rascunh", "proposta", "especificaç", "especificac"];
    let actions = [
        "ger", "cri", "prepar", "escrev", "redig", "mont", "edit", "alter", "atualiz", "revis",
        "ajust", "refin", "formaliz", "consolid", "faz",
    ];
    let terms: Vec<_> = words
        .split(|character: char| !character.is_alphabetic())
        .collect();
    terms
        .iter()
        .any(|word| names.iter().any(|name| word.starts_with(name)))
        && terms
            .iter()
            .any(|word| actions.iter().any(|action| word.starts_with(action)))
}

fn confirms_proposal(words: &str) -> bool {
    let request = words
        .strip_prefix("gostei")
        .unwrap_or(words)
        .trim_start_matches([',', '.', '!', ' ']);
    matches!(
        request,
        "pode implementar"
            | "pode publicar"
            | "aprovar e executar"
            | "publicar proposta"
            | "enviar para ti"
            | "colocar na fila"
            | "confirmar proposta"
    )
}

fn catalog_draft_requested(mode: &str, words: &str) -> bool {
    mode == "mock" && (words == REQUEST_CATALOG_DRAFT || development_intent(words))
}

pub(crate) fn development_intent(words: &str) -> bool {
    static REQUEST: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(
            r"\b(?:cri(?:ar|e|amos|ação)|mont(?:ar|e|aria)|desenvolv\w*|implement\w*|planej\w*|adicion\w*|alter\w*|modific\w*|ajust\w*|inclu\w*|constru\w*|nov[oa]s?|quer(?:o|ia)|gostaria|precis(?:o|amos))\b",
        )
        .unwrap()
    });
    [
        "dashboard",
        "dashboards",
        "painel",
        "painéis",
        "tela",
        "telas",
        "aba",
        "abas",
        "formulário",
        "formulários",
        "formulario",
        "formularios",
        "excel",
        "pizza",
        "rosca",
        "gráfico de barras",
        "grafico de barras",
    ]
    .iter()
    .any(|word| {
        if word.contains(' ') {
            words.contains(word)
        } else {
            words
                .split(|c: char| !c.is_alphabetic())
                .any(|part| part == *word)
        }
    }) && REQUEST.is_match(words)
        && ![
            "quero consultar",
            "gostaria de consultar",
            "quero abrir",
            "quero ver",
            "preciso consultar",
        ]
        .iter()
        .any(|prefix| words.starts_with(prefix) && !words.contains("nov"))
}

fn recipe(area: &str, words: &str) -> Option<(&'static str, &'static str, &'static str)> {
    match area {
        "comercial"
            if words == REQUEST_CATALOG_DRAFT
                || words.contains("nota")
                || words.contains("faturamento") =>
        {
            Some((
                "Dashboard de notas fiscais",
                "Acompanhe quantidade, valor e gráfico diário. Filtre por filial autorizada e período. Atualize a cada 30 segundos pela API. Critérios: valores conferem com SF2, canceladas e excluídas ficam de fora, e outras filiais retornam 403.",
                "invoice_dashboard",
            ))
        }
        "compras"
            if words == REQUEST_CATALOG_DRAFT
                || words.contains("excel")
                || words.contains("export") =>
        {
            Some((
                "Exportação Excel de pedidos",
                "Filtre pedidos SC7 por filial e período e exporte para Excel. Critérios: arquivo XLSX legível, totais e resultados autorizados e nenhum registro de outra filial.",
                "purchase_export",
            ))
        }
        _ => None,
    }
}

fn invoice_intent(words: &str) -> Option<(String, String, String)> {
    static BRANCH: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"filial\s+(\d{2})\b").unwrap());
    static DATES: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"\b\d{4}-\d{2}-\d{2}\b").unwrap());
    let branch = BRANCH.captures(words)?.get(1)?.as_str().to_owned();
    let today = Utc::now().with_timezone(&Sao_Paulo).date_naive();
    let dates: Vec<String> = DATES
        .find_iter(words)
        .map(|found| found.as_str().to_owned())
        .collect();
    let (from, to) = match dates.as_slice() {
        [from, to] => (from.clone(), to.clone()),
        [single] => (single.clone(), single.clone()),
        [] if words.contains("hoje") => (today.to_string(), today.to_string()),
        [] if words.contains("ontem") => {
            let date = today.pred_opt()?.to_string();
            (date.clone(), date)
        }
        _ => return None,
    };
    Some((branch, from, to))
}

fn invoice_reply(data: &Value) -> String {
    let count = data["count"].as_i64().unwrap_or_default();
    format!(
        "Foram emitidas **{count} notas fiscais válidas** na filial {} no período de {} a {}. Fonte: ERP simulado SF2, America/Sao_Paulo. Canceladas e excluídas fora do total. Consulta em {}.",
        data["filters"]["branch_id"].as_str().unwrap_or(""),
        data["filters"]["date_from"].as_str().unwrap_or(""),
        data["filters"]["date_to"].as_str().unwrap_or(""),
        data["as_of"].as_str().unwrap_or("")
    )
}

pub async fn tool_call(
    app: &App,
    user: &User,
    area: &str,
    name: &str,
    args: Value,
) -> ApiResult<Value> {
    user.area(area)?;
    if !enterprise_mcp::catalog()
        .iter()
        .any(|tool| tool["name"] == name)
    {
        return Err(bad("Ferramenta fora do catálogo."));
    }
    let identity = enterprise_mcp::Identity {
        user_id: user.id.to_string(),
        area: area.into(),
        branches: user.branches.clone(),
        all_read_tools: user.role == "keyuser" || user.admin(),
        exp: Utc::now().timestamp() + 60,
    };
    let token = enterprise_mcp::issue_token(&app.mcp_secret, &identity);
    let rpc = |request: Value| {
        app.http
            .post(&app.mcp_url)
            .timeout(Duration::from_secs(8))
            .bearer_auth(&token)
            .header("Accept", "application/json, text/event-stream")
            .header("MCP-Protocol-Version", "2025-11-25")
            .json(&request)
    };
    let unavailable = || {
        ApiError(
            StatusCode::BAD_GATEWAY,
            "O ERP de demonstração está indisponível.",
        )
    };
    let initialized: Value = rpc(json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{
        "protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"enterprise-portal","version":env!("CARGO_PKG_VERSION")}
    }})).send().await.map_err(|_| unavailable())?.error_for_status().map_err(|_| unavailable())?
        .json().await.map_err(|_| unavailable())?;
    if initialized["result"]["protocolVersion"] != "2025-11-25" {
        return Err(unavailable());
    }
    rpc(json!({"jsonrpc":"2.0","method":"notifications/initialized"}))
        .send()
        .await
        .map_err(|_| unavailable())?
        .error_for_status()
        .map_err(|_| unavailable())?;
    let response = rpc(json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":name,"arguments":args}}))
        .send()
        .await
        .map_err(|_| unavailable())?
        .error_for_status()
        .map_err(|_| unavailable())?;
    let response: Value = response.json().await.map_err(|_| unavailable())?;
    let result = &response["result"];
    let data = result
        .get("structuredContent")
        .cloned()
        .unwrap_or(Value::Null);
    let denied = result["isError"] == true || data.is_null();
    sqlx::query("INSERT INTO portal_audit(user_id,action,area,detail) VALUES($1,'mcp',$2,$3)")
        .bind(user.id)
        .bind(area)
        .bind(json!({"tool":name,"denied":denied,"request_id":Uuid::new_v4()}))
        .execute(&app.db)
        .await?;
    if denied {
        let code = data["code"]
            .as_str()
            .or_else(|| data["error"]["code"].as_str())
            .unwrap_or("");
        return Err(match code {
            "FORBIDDEN" | "forbidden" | "scope_forbidden" | "branch_forbidden" => forbidden(),
            "TIMEOUT" | "timeout" | "UNAVAILABLE" | "unavailable" => unavailable(),
            _ if code.contains("forbid") || code.contains("denied") => forbidden(),
            _ => bad("Os filtros informados foram rejeitados pelo ERP."),
        });
    }
    Ok(data)
}

async fn erp(
    State(app): State<App>,
    Extension(session): Extension<Session>,
    Path(tool): Path<String>,
    Json(mut body): Json<Value>,
) -> ApiResult<Json<Value>> {
    let values = body
        .as_object_mut()
        .ok_or_else(|| bad("Informe filtros em JSON."))?;
    let area = values
        .remove("area")
        .and_then(|area| area.as_str().map(str::to_owned))
        .unwrap_or(session.user.area.clone());
    Ok(Json(
        tool_call(&app, &session.user, &area, &tool, body).await?,
    ))
}

pub async fn context(app: &App, id: Uuid) -> ApiResult<Vec<Value>> {
    let history = sqlx::query_as::<_, (i64,String,String)>(
        "(SELECT id,role,text FROM messages WHERE conversation_id=$1
         AND id>COALESCE((SELECT through_id FROM chat_checkpoints WHERE conversation_id=$1),0)
         ORDER BY id DESC LIMIT $2)
         UNION (SELECT id,role,text FROM messages WHERE conversation_id=$1 AND role='user' ORDER BY id LIMIT 1)
         ORDER BY id",
    ).bind(id).bind(memory_context::RECENT_MESSAGES).fetch_all(&app.db);
    let draft = sqlx::query_as::<_, (i64, Value)>(
        "SELECT id,metadata#>'{draft,spec}' FROM messages WHERE conversation_id=$1
         AND metadata#>>'{draft,spec,review_only}'='true' ORDER BY id DESC LIMIT 1",
    )
    .bind(id)
    .fetch_optional(&app.db);
    let (history, draft) = tokio::try_join!(history, draft)?;
    Ok(build_context(history, draft, memory_context::RECENT_BYTES))
}

fn build_context(
    mut messages: Vec<(i64, String, String)>,
    draft: Option<(i64, Value)>,
    byte_limit: usize,
) -> Vec<Value> {
    let mut context = Vec::new();
    let mut remaining = byte_limit;
    if let Some(index) = messages.iter().position(|message| message.1 == "user") {
        let origin = messages.remove(index);
        if let Some(next) = remaining.checked_sub(origin.2.len() + 32) {
            remaining = next;
            context.push(origin);
        }
    }
    if let Some((id, spec)) = draft {
        let details: serde_json::Map<_, _> = [
            "title",
            "objective",
            "scope",
            "acceptance_criteria",
            "dependencies",
            "build_checks",
        ]
        .into_iter()
        .filter_map(|field| {
            spec.get(field)
                .map(|value| (field.to_owned(), value.clone()))
        })
        .collect();
        let content = format!(
            "Último rascunho registrado. Considere ajustes posteriores do usuário.\n{}",
            Value::Object(details)
        );
        if let Some(next) = remaining.checked_sub(content.len() + 32) {
            remaining = next;
            messages.retain(|message| message.0 != id);
            context.push((id, "assistant".into(), content));
        }
    }
    for message in messages.into_iter().rev() {
        let Some(next) = remaining.checked_sub(message.2.len() + 32) else {
            break;
        };
        remaining = next;
        context.push(message);
    }
    context.sort_unstable_by_key(|message| message.0);
    context
        .into_iter()
        .map(|(_, role, content)| json!({"role":role,"content":content}))
        .collect()
}

#[cfg(test)]
mod proposal_tests {
    use super::*;

    #[test]
    fn routes_development_status_questions_without_treating_invoice_status_as_a_task() {
        assert!(asks_task_status(
            "alguma atualização dessa tarefa que criamos?"
        ));
        assert!(asks_task_status("em que pé está a rev-24?"));
        assert!(asks_task_status("ela só travou"));
        assert!(!asks_task_status("qual é o status das notas da filial?"));
        assert!(!asks_task_status(
            "pode atualizar a proposta da tarefa com status das notas?"
        ));
        assert_eq!(task_code("Andamento da REV-24?"), Some("REV-24"));
        assert_eq!(task_code("Como está a CPS-8?"), Some("CPS-8"));
    }

    #[test]
    fn drafting_requires_an_explicit_request() {
        assert!(!requests_draft(
            "Ai o que eu pensei: criamos uma subárea chamada NF"
        ));
        assert!(!requests_draft(
            "E aí a dashboard consultaria os dados direto do banco, certo?"
        ));
        assert!(requests_draft(
            "Pode só editar a proposta pra deixar igual sugeriu?"
        ));
        assert!(requests_draft(
            "Você pode montar um rascunho sobre o que conversamos?"
        ));
    }

    #[test]
    fn development_requests_include_new_screens_and_preserve_existing_dashboard_queries() {
        for text in [
            "quero criar uma tela para contas a receber",
            "preciso montar um painel",
            "pode adicionar um gráfico de barras ao dashboard?",
            "pode gerar o rascunho para eu revisar?",
            "aprovar e executar",
        ] {
            assert!(requests_development(text), "{text}");
        }
        for text in [
            "pode me ajudar a consultar os dados no painel?",
            "quero consultar as notas no painel existente",
            "onde fica a aba de vendas?",
        ] {
            assert!(!requests_development(text), "{text}");
        }
    }

    #[test]
    fn retains_many_turns_and_prioritizes_origin_latest_draft_and_recent_changes() {
        let messages: Vec<_> = (1..=40)
            .map(|id| {
                (
                    id,
                    if id % 2 == 1 { "user" } else { "assistant" }.into(),
                    format!("Ajuste {id} — NF"),
                )
            })
            .collect();
        let full = build_context(messages.clone(), None, memory_context::RECENT_BYTES);
        assert_eq!(full.len(), 40);
        assert_eq!(full[4]["content"], "Ajuste 5 — NF");
        let bounded = build_context(
            messages,
            Some((10, json!({"scope":["Pizza"],"title":"NF","nonce":"omit"}))),
            290,
        );
        assert_eq!(bounded[0]["content"], "Ajuste 1 — NF");
        assert!(bounded[1]["content"].as_str().unwrap().contains("Pizza"));
        assert!(!bounded[1]["content"].as_str().unwrap().contains("nonce"));
        assert_eq!(bounded.last().unwrap()["content"], "Ajuste 40 — NF");
        assert!(bounded.len() < 40);
    }

    #[test]
    fn approval_does_not_request_another_draft() {
        assert!(confirms_proposal("gostei!! pode publicar"));
        assert!(confirms_proposal("pode publicar"));
        assert!(confirms_proposal("aprovar e executar"));
        assert!(confirms_proposal("enviar para ti"));
        assert!(!confirms_proposal("gostei não, pode publicar"));
        assert!(!confirms_proposal("pode publicar?"));
        assert!(!confirms_proposal("pode gerar outro rascunho"));
    }

    #[test]
    fn real_planning_does_not_instantly_create_a_catalog_draft() {
        let idea = "estou pensando em implementar um dashboard de notas com gráfico de barras e pizza de emitidas e canceladas";
        assert!(development_intent(idea));
        assert!(!catalog_draft_requested("real", idea));
        assert!(catalog_draft_requested("mock", idea));
        assert!(!catalog_draft_requested("real", REQUEST_CATALOG_DRAFT));
        assert!(catalog_draft_requested("mock", REQUEST_CATALOG_DRAFT));
        assert_eq!(
            recipe("comercial", REQUEST_CATALOG_DRAFT).unwrap().2,
            "invoice_dashboard"
        );
        assert!(recipe("rh", REQUEST_CATALOG_DRAFT).is_none());
    }
}
