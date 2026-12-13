mod analytics;
mod auth;
mod catalog;
pub mod mirror;
mod query;

use std::{sync::Arc, time::Duration};

use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

pub use auth::{Identity, issue_token};
pub use catalog::catalog;

pub fn catalog_for(area: &str, all_read_tools: bool) -> Vec<Value> {
    catalog()
        .into_iter()
        .filter(|tool| {
            all_read_tools
                || tool["name"]
                    .as_str()
                    .is_some_and(|name| query::allowed(area, name))
        })
        .collect()
}

pub const AREAS: [(&str, &str); 15] = [
    ("direcao", "Direção"),
    ("rh", "Recursos Humanos"),
    ("ti", "Tecnologia da Informação"),
    ("comercial", "Comercial"),
    ("marketing", "Marketing"),
    ("pricing", "Pricing"),
    ("faturamento", "Faturamento"),
    ("financeiro", "Financeiro"),
    ("fiscal", "Fiscal"),
    ("contabilidade", "Contabilidade"),
    ("compras", "Compras"),
    ("supply", "Supply"),
    ("comex", "Comex"),
    ("logistica", "Logística"),
    ("qualidade", "Qualidade"),
];

const PROTOCOL: &str = "2025-11-25";

#[derive(Clone)]
pub struct McpState {
    pool: PgPool,
    secret: Arc<str>,
    clock: Arc<dyn Fn() -> DateTime<Utc> + Send + Sync>,
}

impl McpState {
    pub fn new(pool: PgPool, secret: String) -> Self {
        Self::with_clock(pool, secret, Utc::now)
    }

    pub fn with_clock(
        pool: PgPool,
        secret: String,
        clock: impl Fn() -> DateTime<Utc> + Send + Sync + 'static,
    ) -> Self {
        Self {
            pool,
            secret: secret.into(),
            clock: Arc::new(clock),
        }
    }
}

pub fn router(state: McpState) -> Router {
    Router::new()
        .route("/mcp", post(handle_mcp).get(stream_disabled))
        .route("/health", get(|| async { StatusCode::NO_CONTENT }))
        .route("/ready", get(readiness))
        .layer(DefaultBodyLimit::max(8192))
        .with_state(state)
}

fn authenticate(
    state: &McpState,
    headers: &HeaderMap,
) -> Result<(Identity, DateTime<Utc>), StatusCode> {
    // The private client is server-to-server. Browser origins are outside the trust boundary.
    if headers.contains_key(header::ORIGIN) {
        return Err(StatusCode::FORBIDDEN);
    }
    let token = headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .ok_or(StatusCode::UNAUTHORIZED)?;
    let now = (state.clock)();
    auth::verify(&state.secret, token, now.timestamp())
        .map(|identity| (identity, now))
        .ok_or(StatusCode::UNAUTHORIZED)
}

fn supported_protocol(version: &str) -> bool {
    matches!(version, PROTOCOL | "2025-06-18" | "2025-03-26")
}

async fn stream_disabled(State(state): State<McpState>, headers: HeaderMap) -> StatusCode {
    match authenticate(&state, &headers) {
        Ok(_) => StatusCode::METHOD_NOT_ALLOWED,
        Err(status) => status,
    }
}

async fn readiness(State(state): State<McpState>) -> StatusCode {
    let result = tokio::time::timeout(
        Duration::from_secs(4),
        sqlx::query_scalar::<_, bool>("SELECT EXISTS (SELECT 1 FROM api.branches)")
            .fetch_one(&state.pool),
    )
    .await;
    if matches!(result, Ok(Ok(true))) {
        StatusCode::NO_CONTENT
    } else {
        StatusCode::SERVICE_UNAVAILABLE
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ToolParams {
    name: String,
    #[serde(default = "empty_object")]
    arguments: Value,
    #[serde(default, rename = "_meta")]
    _meta: Option<Value>,
}

fn empty_object() -> Value {
    json!({})
}

async fn handle_mcp(
    State(state): State<McpState>,
    headers: HeaderMap,
    Json(request): Json<Value>,
) -> Response {
    let (identity, now) = match authenticate(&state, &headers) {
        Ok(authorized) => authorized,
        Err(status) => return status.into_response(),
    };
    if headers
        .get("MCP-Protocol-Version")
        .is_some_and(|value| !value.to_str().is_ok_and(supported_protocol))
    {
        return StatusCode::BAD_REQUEST.into_response();
    }
    let id = request.get("id").cloned();
    let Some(method) = request.get("method").and_then(Value::as_str) else {
        return rpc_error(Value::Null, -32600, "Invalid Request");
    };
    if request.get("jsonrpc").and_then(Value::as_str) != Some("2.0")
        || id
            .as_ref()
            .is_some_and(|id| !id.is_string() && !id.is_i64() && !id.is_u64())
    {
        return rpc_error(Value::Null, -32600, "Invalid Request");
    }
    let Some(id) = id else {
        return StatusCode::ACCEPTED.into_response();
    };
    let params = request.get("params").cloned().unwrap_or_else(empty_object);
    let result = match method {
        "initialize" => {
            let version = params
                .get("protocolVersion")
                .and_then(Value::as_str)
                .filter(|version| supported_protocol(version))
                .unwrap_or(PROTOCOL);
            json!({
                "protocolVersion":version,
                "serverInfo":{"name":"enterprise-sandbox-erp","version":env!("CARGO_PKG_VERSION")},
                "capabilities":{"tools":{"listChanged":false}},
            })
        }
        "ping" => empty_object(),
        "tools/list" => json!({"tools": catalog_for(&identity.area, identity.all_read_tools)}),
        "tools/call" => {
            let Ok(params) = serde_json::from_value::<ToolParams>(params) else {
                return rpc_error(id, -32602, "Invalid params");
            };
            if !catalog::known(&params.name) {
                return rpc_error(id, -32602, "Unknown tool");
            }
            let start = std::time::Instant::now();
            let (data, error, status) = match query::call(
                &state.pool,
                &identity,
                &params.name,
                params.arguments,
                now,
            )
            .await
            {
                Ok(value) => (value, false, "ok"),
                Err(error) => (
                    json!({"code":error.code,"message":error.message}),
                    true,
                    error.code,
                ),
            };
            eprintln!(
                "{}",
                json!({
                    "event":"erp.tool.call", "correlation_id":Uuid::new_v4(), "user_id":identity.user_id,
                    "area":identity.area, "tool":params.name, "status":status,
                    "duration_ms":start.elapsed().as_millis(), "at":now.to_rfc3339(),
                })
            );
            json!({"content":[{"type":"text","text":data.to_string()}],"structuredContent":data,"isError":error})
        }
        _ => return rpc_error(id, -32601, "Method not found"),
    };
    Json(json!({"jsonrpc":"2.0","id":id,"result":result})).into_response()
}

fn rpc_error(id: Value, code: i32, message: &str) -> Response {
    Json(json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}})).into_response()
}
