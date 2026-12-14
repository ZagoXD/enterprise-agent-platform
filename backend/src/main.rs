mod auth;
mod chat;
mod extension_code;
mod files;
mod generated;
mod github;
mod hub;
mod invoice_pdf;
mod knowledge;
mod llm;
mod memory_context;
mod mirror;
mod outlook;

use axum::{
    Json, Router,
    extract::State,
    http::{HeaderValue, StatusCode, header},
    middleware,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde_json::{Value, json};
use sqlx::{PgPool, postgres::PgPoolOptions};
use std::{env, time::Duration};
use tower::ServiceExt;
use tower_http::{
    services::{ServeDir, ServeFile},
    set_header::SetResponseHeaderLayer,
};

#[derive(Clone)]
struct App {
    db: PgPool,
    http: reqwest::Client,
    llm_mode: String,
    github_mode: String,
    mcp_url: String,
    mcp_secret: String,
    secure: bool,
}

fn config(key: &str, fallback: &str) -> String {
    env::var(key)
        .ok()
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| fallback.into())
}

#[derive(Debug)]
struct ApiError(StatusCode, &'static str);

type ApiResult<T> = Result<T, ApiError>;

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.0, Json(json!({"error":self.1,"message":self.1}))).into_response()
    }
}
impl From<sqlx::Error> for ApiError {
    fn from(error: sqlx::Error) -> Self {
        let code = error
            .as_database_error()
            .and_then(sqlx::error::DatabaseError::code);
        tracing::error!(database_code = ?code, "falha no banco do portal");
        Self(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Falha ao acessar o portal.",
        )
    }
}

fn bad(message: &'static str) -> ApiError {
    ApiError(StatusCode::BAD_REQUEST, message)
}
fn forbidden() -> ApiError {
    ApiError(StatusCode::FORBIDDEN, "Acesso negado para este escopo.")
}
fn missing() -> ApiError {
    ApiError(StatusCode::NOT_FOUND, "Registro não encontrado.")
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(config("RUST_LOG", "info"))
        .init();
    let process = env::args().nth(1).unwrap_or_else(|| "serve".into());
    if process == "outlook-check" {
        outlook::check_configuration()?;
        return Ok(());
    }
    if matches!(
        process.as_str(),
        "verify-extensions" | "verify-extensions-data"
    ) {
        let root = env::args()
            .nth(2)
            .unwrap_or_else(|| config("GENERATED_EXTENSIONS_DIR", "/app/extensions"));
        generated::verify_directory(root.as_ref(), process == "verify-extensions-data").await?;
        return Ok(());
    }
    let app = App {
        db: PgPoolOptions::new()
            .max_connections(12)
            .connect(&env::var("DATABASE_URL")?)
            .await?,
        http: reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(60))
            .redirect(reqwest::redirect::Policy::none())
            .build()?,
        llm_mode: config("LLM_MODE", "mock"),
        github_mode: config("GITHUB_MODE", "mock"),
        mcp_url: config("MCP_URL", "http://mcp:8090/mcp"),
        mcp_secret: env::var("MCP_SECRET")?,
        secure: config("APP_URL", "http://localhost:8080").starts_with("https://"),
    };
    if !["mock", "real"].contains(&app.llm_mode.as_str())
        || !["mock", "real"].contains(&app.github_mode.as_str())
        || app.mcp_secret.len() < 32
    {
        return Err("Configuração de modo ou MCP_SECRET inválida".into());
    }
    if config("APP_ENV", "local") != "local" {
        return Err("Este sandbox exige APP_ENV=local".into());
    }
    if process == "worker-ready" {
        let profile = env::args().nth(2).ok_or("informe o perfil do worker")?;
        let recent: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM worker_slots WHERE kind=$1 AND last_seen>now()-interval '45 seconds')")
            .bind(profile).fetch_one(&app.db).await?;
        return if recent {
            Ok(())
        } else {
            Err("Worker indisponível".into())
        };
    }
    sqlx::migrate!().run(&app.db).await?;
    match process.as_str() {
        "seed" => {
            auth::seed(&app).await?;
            knowledge::seed(&app).await?;
        }
        "worker" => {
            let profile = env::args().nth(2).ok_or("informe o perfil do worker")?;
            if !["spec", "dev", "qa", "ci", "merge"].contains(&profile.as_str()) {
                return Err("perfil inválido".into());
            }
            let slots = match profile.as_str() {
                "dev" => config("DEV_WORKERS", "2").parse::<u32>()?.clamp(1, 8),
                "qa" => config("QA_WORKERS", "1").parse::<u32>()?.clamp(1, 4),
                _ => 1,
            };
            let handles = (0..slots)
                .map(|index| {
                    let db = app.db.clone();
                    let profile = profile.clone();
                    tokio::spawn(async move { hub::worker_loop(db, &profile, index).await })
                })
                .collect::<Vec<_>>();
            for handle in handles {
                handle.await?;
            }
        }
        "preflight" => {
            let _ = readiness(State(app.clone())).await.map_err(|e| e.1)?;
            let role = config("PREFLIGHT_ROLE", "chat");
            if app.llm_mode == "real" && role != "github" {
                llm::preflight(&app.http).await?;
            }
            if app.github_mode == "real" && role == "github" {
                github::preflight().await?;
            }
            println!("Conexões e configuração verificadas. Sem chamadas de inferência.");
        }
        "serve" => {
            auth::seed(&app).await?;
            knowledge::seed(&app).await?;
            tokio::spawn(hub::maintain_agent_logs(app.db.clone()));
            tokio::spawn(memory_context::compact_loop(app.clone()));
            let secured = Router::new()
                .route("/api/me", get(auth::me))
                .route("/api/logout", post(auth::logout))
                .route("/api/areas/{area}", get(knowledge::area))
                .merge(chat::routes())
                .merge(memory_context::routes())
                .merge(knowledge::routes())
                .merge(files::routes())
                .merge(generated::routes())
                .merge(outlook::routes())
                .merge(hub::routes())
                .layer(axum::Extension(app.db.clone()))
                .route_layer(middleware::from_fn_with_state(app.clone(), auth::require));
            let dist = config("PORTAL_DIST", "/app/portal/dist");
            let router = Router::new().merge(secured)
                .route("/api/login", post(auth::login))
                .route("/health", get(|| async { Json(json!({"status":"ok"})) }))
                .route("/ready", get(readiness))
                .fallback_service(ServeDir::new(&dist).not_found_service(ServeFile::new(format!("{dist}/index.html"))))
                .layer(SetResponseHeaderLayer::if_not_present(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff")))
                .layer(SetResponseHeaderLayer::if_not_present(header::CONTENT_SECURITY_POLICY,
                     HeaderValue::from_static("default-src 'self'; script-src 'self'; connect-src 'self'; object-src 'none'; frame-ancestors 'none'; base-uri 'none'; img-src 'self' data:; style-src 'self' 'unsafe-inline'")))
                .with_state(app);
            let listener = tokio::net::TcpListener::bind("0.0.0.0:8080").await?;
            tracing::info!("portal disponível na porta 8080");
            let framework = laravel::Application::configure()
                .with_routing(|routing, _| {
                    routing.health("/up");
                })
                .create();
            framework
                .boot()
                .await
                .map_err(|error| format!("{error:?}"))?;
            let framework = framework.into_router();
            let router = router.route(
                "/up",
                get(move |request: axum::extract::Request| async move {
                    match framework.oneshot(request).await {
                        Ok(response) => response,
                        Err(never) => match never {},
                    }
                }),
            );
            axum::serve(listener, router).await?;
        }
        _ => return Err("processo desconhecido".into()),
    }
    Ok(())
}

async fn readiness(State(app): State<App>) -> ApiResult<Json<Value>> {
    let unavailable = || ApiError(StatusCode::SERVICE_UNAVAILABLE, "MCP ou fila indisponível.");
    sqlx::query("SELECT 1").execute(&app.db).await?;
    let mcp_health = format!("{}/ready", app.mcp_url.trim_end_matches("/mcp"));
    app.http
        .get(mcp_health)
        .timeout(Duration::from_secs(3))
        .send()
        .await
        .map_err(|_| unavailable())?
        .error_for_status()
        .map_err(|_| unavailable())?;
    check_redis().await.map_err(|_| unavailable())?;
    Ok(Json(
        json!({"status":"ready","postgres":true,"mcp":true,"redis":true}),
    ))
}

async fn check_redis() -> Result<(), Box<dyn std::error::Error>> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let host = config("REDIS_URL", "redis://redis:6379");
    let host = host.strip_prefix("redis://").ok_or("Redis URL inválida")?;
    tokio::time::timeout(Duration::from_secs(2), async {
        let mut stream = tokio::net::TcpStream::connect(host).await?;
        stream.write_all(b"*1\r\n$4\r\nPING\r\n").await?;
        let mut reply = [0; 7];
        stream.read_exact(&mut reply).await?;
        if &reply == b"+PONG\r\n" {
            Ok(())
        } else {
            Err(std::io::Error::other("Redis indisponível"))
        }
    })
    .await??;
    Ok(())
}
