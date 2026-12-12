use crate::{
    ApiError, ApiResult, App,
    auth::{Session, User},
    bad, forbidden, hub, knowledge, llm, missing,
};
use axum::{
    Extension, Json, Router,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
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
}

async fn history(
    State(app): State<App>,
    Extension(session): Extension<Session>,
    Query(query): Query<ChatQuery>,
) -> ApiResult<Json<Value>> {
    session.user.area(&query.area)?;
    let conversations: Vec<Value> = sqlx::query_scalar(
        "SELECT jsonb_build_object('id',id,'title',title)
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
    let messages = if let Some(id) = id {
        conversation(&app, &session.user, &query.area, id).await?;
        messages(&app, id).await?
    } else {
        vec![]
    };
    Ok(Json(
        json!({"conversations":conversations,"messages":messages,"conversation_id":id}),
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

async fn messages(app: &App, id: Uuid) -> ApiResult<Vec<Value>> {
    Ok(sqlx::query_scalar("SELECT jsonb_build_object('id',id,'role',role,'text',text,'date',created_at) || metadata
        FROM (SELECT * FROM messages WHERE conversation_id=$1 ORDER BY id DESC LIMIT 100) recent ORDER BY id")
        .bind(id).fetch_all(&app.db).await?)
}

#[derive(Deserialize)]
struct ChatInput {
    area: String,
    text: String,
    conversation_id: Option<Uuid>,
    proposal_id: Option<Uuid>,
    proposal_revision: Option<i32>,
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
    if headers
        .get("accept")
        .and_then(|header| header.to_str().ok())
        .is_some_and(|accept| accept.contains("text/event-stream"))
    {
        let stream = async_stream::stream! {
            let (sender,mut receiver)=tokio::sync::mpsc::channel(32);
            let pending=reply(&app,&session.user,input,Some(&sender));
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
        return Ok(Sse::new(stream)
            .keep_alive(axum::response::sse::KeepAlive::default())
            .into_response());
    }
    Ok(Json(reply(&app, &session.user, input, None).await?).into_response())
}

async fn reply(
    app: &App,
    user: &User,
    input: ChatInput,
    deltas: Option<&tokio::sync::mpsc::Sender<String>>,
) -> ApiResult<Value> {
    let area = input.area.as_str();
    let text = input.text.trim();
    let id = if let Some(id) = input.conversation_id {
        conversation(app, user, area, id).await?;
        id
    } else {
        let id = Uuid::new_v4();
        sqlx::query("INSERT INTO conversations(id,user_id,area,title) VALUES ($1,$2,$3,$4)")
            .bind(id)
            .bind(user.id)
            .bind(area)
            .bind(text.chars().take(70).collect::<String>())
            .execute(&app.db)
            .await?;
        id
    };
    let words = text.to_lowercase();
    let normalized = words.trim_end_matches(['.', '!', ' ']);
    let mut metadata = json!({});
    let answer;
    let mut next_draft = None;
    let mut review_spec = None;
    let mut reopen_discussion = false;
    if confirms_proposal(normalized) {
        if user.role == "employee" {
            return Err(forbidden());
        }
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
                                "Proposta aprovada. O Dev vai implementar com o espelho. Após o QA, o gateway abre o PR e acompanha os checks até o merge.".into()
                            } else {
                                "Proposta aprovada. O Dev vai implementar com o espelho e os checks automáticos vão validar a publicação local.".into()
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
        if user.role == "employee" {
            answer = "Um keyuser da área pode enviar a proposta. Posso ajudar a definir os requisitos aqui.".into();
        } else if let Some((title, description, kind)) = recipe(area, normalized) {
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
    } else if words.starts_with("lembre que prefiro ")
        || (app.llm_mode == "mock" && words.starts_with("prefiro "))
    {
        let preference = if words.contains("gráfic") && words.contains("diári") {
            "Prefere exibição de gráficos diários."
        } else if words.contains("tabela") {
            "Prefere apresentação dos resultados em tabelas."
        } else {
            ""
        };
        if preference.is_empty() {
            answer="Posso memorizar preferências de gráficos diários ou apresentação em tabelas. Você também pode revisar suas preferências em Memória.".into();
        } else {
            metadata["memory_candidate"] =
                knowledge::candidate(&app.db, user.id, area, preference, Some(id)).await?;
            answer="Registrei a preferência como candidata. Confirme em Memória para usá-la em outras conversas.".into();
        }
    } else if app.llm_mode == "real" {
        let mut data = llm::chat(app, user, area, id, text, deltas).await?;
        review_spec = data
            .as_object_mut()
            .and_then(|fields| fields.remove("review_spec"));
        reopen_discussion = review_spec.is_none() && development_intent(&words);
        if reopen_discussion {
            metadata["proposal_discussion"] = json!(true);
        }
        metadata["source"] = json!("openai");
        answer = if review_spec.is_some() {
            if user.role == "employee" {
                "Preparei a proposta para revisão. Um keyuser da área pode registrá-la no Development Hub.".into()
            } else {
                "Salvei o rascunho no Development Hub para revisão. Você pode pedir ajustes aqui no chat.".into()
            }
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
        let preferences = knowledge::approved(&app.db, user.id, area).await?;
        let docs = knowledge::documents(&app.db, area, "").await?;
        let description = docs
            .first()
            .and_then(|doc| doc["body"].as_str())
            .unwrap_or("Escolha uma consulta do catálogo.");
        answer = if preferences.is_empty() {
            format!(
                "{description}\n\nPosso consultar notas fiscais ou refinar uma solicitação disponível para a área."
            )
        } else {
            format!(
                "{description}\n\nPreferência confirmada para este setor: {}",
                preferences.join(" ")
            )
        };
    }
    let mut tx = app.db.begin().await?;
    if let Some(spec) = review_spec {
        let actor = user.actor(area);
        let draft = if actor.can_write || actor.is_admin {
            let draft = hub::create_review_draft(&mut tx, &actor, &spec)
                .await
                .map_err(|error| ApiError(error.0, error.1))?;
            next_draft = Some(draft.clone());
            draft
        } else {
            json!({"title":spec["title"],"spec":spec})
        };
        metadata["draft"] = draft;
    }
    sqlx::query("INSERT INTO messages(conversation_id,role,text,metadata) VALUES ($1,'user',$2,'{}'),($1,'assistant',$3,$4)")
        .bind(id).bind(text).bind(&answer).bind(&metadata).execute(&mut *tx).await?;
    sqlx::query("UPDATE conversations SET touched_at=now(),current_draft=CASE WHEN $3 THEN NULL ELSE COALESCE($2,current_draft) END WHERE id=$1")
        .bind(id).bind(next_draft).bind(reopen_discussion).execute(&mut *tx).await?;
    tx.commit().await?;
    metadata["text"] = json!(answer);
    metadata["conversation_id"] = json!(id);
    Ok(metadata)
}

const REQUEST_CATALOG_DRAFT: &str = "gerar rascunho do catálogo";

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

fn development_intent(words: &str) -> bool {
    [
        "dashboard",
        "painel",
        "excel",
        "pizza",
        "rosca",
        "gráfico de barras",
        "grafico de barras",
    ]
    .iter()
    .any(|word| words.contains(word))
        && [
            "quer",
            "gostaria",
            "crie",
            "criar",
            "preciso",
            "adicionar",
            "implement",
            "export",
            "mont",
            "pode",
            "ajust",
            "inclu",
            "e se",
        ]
        .iter()
        .any(|word| words.contains(word))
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
    Ok(messages(app, id)
        .await?
        .into_iter()
        .rev()
        .take(12)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .map(|message| {
            let mut content = message["text"].as_str().unwrap_or_default().to_owned();
            let spec = &message["draft"]["spec"];
            if spec["review_only"] == true {
                content.push_str("\nRascunho anterior para revisão: ");
                content.push_str(&spec.to_string());
            }
            json!({"role":message["role"],"content":content})
        })
        .collect())
}

#[cfg(test)]
mod proposal_tests {
    use super::*;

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
