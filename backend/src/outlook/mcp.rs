use super::{ChatAction, DISCONNECTED, Message, linked, messages, prepare, read, revise_preview};
use crate::{ApiResult, App, auth::Session, bad};
use axum::{
    Extension, Json,
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde::Deserialize;
use serde_json::{Value, json};

const LIST: &str = "list_outlook_messages";
const READ: &str = "read_outlook_message";
const SEARCH: &str = "search_outlook_messages";
const PREPARE: &str = "prepare_outlook_message";
const REVISE: &str = "revise_outlook_message";
const PROTOCOL: &str = "2025-11-25";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct List {
    pub(super) limit: u8,
    #[serde(default)]
    pub(super) sent: bool,
    #[serde(default)]
    pub(super) unread: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Read {
    message_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum SearchField {
    Subject,
    From,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Search {
    pub(super) field: SearchField,
    pub(super) query: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Revision {
    pub(super) draft_id: uuid::Uuid,
    pub(super) text: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Prepare {
    text: String,
    message_id: Option<String>,
    to: Option<String>,
    subject: Option<String>,
}

pub(super) enum Call {
    List(List),
    Read(String),
    Search(Search),
    Prepare { text: String, action: ChatAction },
    Revise(Revision),
}

impl Call {
    fn parse(name: &str, arguments: Value) -> Result<Self, serde_json::Error> {
        Ok(match name {
            LIST => Self::List(serde_json::from_value(arguments)?),
            READ => Self::Read(serde_json::from_value::<Read>(arguments)?.message_id),
            SEARCH => Self::Search(serde_json::from_value(arguments)?),
            REVISE => Self::Revise(serde_json::from_value(arguments)?),
            _ => {
                let args: Prepare = serde_json::from_value(arguments)?;
                Self::Prepare {
                    text: args.text,
                    action: ChatAction {
                        kind: "prepare".into(),
                        message_id: args.message_id,
                        to: args.to,
                        subject: args.subject,
                    },
                }
            }
        })
    }

    fn name(&self) -> &'static str {
        match self {
            Self::List(_) => LIST,
            Self::Read(_) => READ,
            Self::Search(_) => SEARCH,
            Self::Prepare { .. } => PREPARE,
            Self::Revise(_) => REVISE,
        }
    }
}

pub(super) enum ResultData {
    Messages(Vec<Message>),
    Draft(Value),
}

pub(super) async fn call(app: &App, session: &Session, operation: Call) -> ApiResult<ResultData> {
    let link = linked(app, session).await?.ok_or(DISCONNECTED)?;
    let name = operation.name();
    let result = match operation {
        Call::List(args) if (1..=20).contains(&args.limit) => {
            messages(app, session, &link, args.sent, args.unread, args.limit)
                .await
                .map(ResultData::Messages)
        }
        Call::List(_) => Err(bad("Solicite entre 1 e 20 e-mails.")),
        Call::Read(id) => read(app, session, &link, &id)
            .await
            .map(|message| ResultData::Messages(vec![message])),
        Call::Search(search) => {
            let field = match search.field {
                SearchField::Subject => "subject",
                SearchField::From => "from",
            };
            let query = search.query.trim();
            if query.is_empty() || query.chars().count() > 240 {
                return Err(bad("Informe um assunto ou remetente válido."));
            }
            let results = if link.provider == "graph" {
                let safe_query: String = query
                    .chars()
                    .map(|c| {
                        if c.is_alphanumeric() || " @.-_+".contains(c) {
                            c
                        } else {
                            ' '
                        }
                    })
                    .collect();
                if safe_query.trim().is_empty() {
                    return Err(bad("Informe um assunto ou remetente válido."));
                }
                super::graph::search(app, &link, field, &safe_query).await
            } else {
                Ok(super::mock_inbox(session, &link))
            };
            results.map(|found| {
                ResultData::Messages(
                    found
                        .into_iter()
                        .filter(|message| match search.field {
                            SearchField::Subject => super::same_phrase(&message.subject, query),
                            SearchField::From => {
                                super::same_phrase(&message.from, query)
                                    || super::same_phrase(&message.sender_name, query)
                            }
                        })
                        .collect(),
                )
            })
        }
        Call::Prepare { text, action } => prepare(app, session, &link, &text, action)
            .await
            .map(ResultData::Draft),
        Call::Revise(revision) => {
            revise_preview(app, session, &link, revision.draft_id, &revision.text)
                .await
                .map(ResultData::Draft)
        }
    };
    sqlx::query(
        "INSERT INTO portal_audit(user_id,action,area,detail) VALUES($1,'outlook.mcp',$2,$3)",
    )
    .bind(session.user.id)
    .bind(&session.user.area)
    .bind(json!({"tool":name,"provider":link.provider,"ok":result.is_ok()}))
    .execute(&app.db)
    .await?;
    result
}

fn catalog() -> Value {
    json!({"tools":[
        {"name":LIST,"description":"Lista os emails recentes da caixa Outlook vinculada à sua sessão.",
         "annotations":{"readOnlyHint":true},"inputSchema":{"type":"object","properties":{
            "limit":{"type":"integer","minimum":1,"maximum":20},"sent":{"type":"boolean"},"unread":{"type":"boolean"}},
            "required":["limit"],"additionalProperties":false}},
        {"name":READ,"description":"Lê um email da caixa Outlook vinculada à sua sessão.",
         "annotations":{"readOnlyHint":true},"inputSchema":{"type":"object","properties":{
            "message_id":{"type":"string"}},"required":["message_id"],"additionalProperties":false}},
        {"name":SEARCH,"description":"Busca emails do Outlook por assunto ou remetente.",
         "annotations":{"readOnlyHint":true},"inputSchema":{"type":"object","properties":{
            "field":{"enum":["subject","from"]},"query":{"type":"string"}},"required":["field","query"],"additionalProperties":false}},
        {"name":REVISE,"description":"Substitui uma prévia que ainda aguarda confirmação.",
         "annotations":{"destructiveHint":false},"inputSchema":{"type":"object","properties":{
            "draft_id":{"type":"string"},"text":{"type":"string"}},"required":["draft_id","text"],"additionalProperties":false}},
        {"name":PREPARE,"description":"Prepara uma prévia de envio para confirmação humana no portal.",
         "annotations":{"destructiveHint":false},"inputSchema":{"type":"object","properties":{
            "text":{"type":"string"},"message_id":{"type":"string"},"to":{"type":"string"},"subject":{"type":"string"}},
            "required":["text"],"additionalProperties":false}}
    ]})
}

pub(super) async fn http(
    State(app): State<App>,
    Extension(session): Extension<Session>,
    Json(request): Json<Value>,
) -> Response {
    let id = request.get("id").cloned();
    let error = |code, message| {
        Json(json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}}))
            .into_response()
    };
    let Some(method) = request["method"]
        .as_str()
        .filter(|_| request["jsonrpc"] == "2.0")
    else {
        return error(-32600, "Requisição JSON-RPC inválida.");
    };
    if id.is_none() {
        return StatusCode::ACCEPTED.into_response();
    }
    let result = match method {
        "initialize" => json!({"protocolVersion":PROTOCOL,"capabilities":{"tools":{}},
            "serverInfo":{"name":"okubo-outlook","version":env!("CARGO_PKG_VERSION")}}),
        "ping" => json!({}),
        "tools/list" => catalog(),
        "tools/call" => {
            let params = &request["params"];
            let Some(name @ (LIST | READ | SEARCH | PREPARE | REVISE)) = params["name"].as_str()
            else {
                return error(-32602, "Ferramenta Outlook desconhecida.");
            };
            let Ok(operation) = Call::parse(name, params["arguments"].clone()) else {
                return error(-32602, "Parâmetros inválidos.");
            };
            let (data, is_error) = match call(&app, &session, operation).await {
                Ok(ResultData::Messages(messages)) => (json!({"messages":messages}), false),
                Ok(ResultData::Draft(draft)) => (draft, false),
                Err(error) => (json!({"code":error.0.as_u16(),"message":error.1}), true),
            };
            json!({"structuredContent":data,"isError":is_error,"content":[{"type":"text","text":data.to_string()}]})
        }
        _ => return error(-32601, "Método desconhecido."),
    };
    Json(json!({"jsonrpc":"2.0","id":id,"result":result})).into_response()
}
