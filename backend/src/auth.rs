use crate::{ApiError, ApiResult, App, forbidden, hub};
use argon2::{
    Argon2, PasswordHash, PasswordHasher, PasswordVerifier,
    password_hash::{SaltString, rand_core::OsRng},
};
use axum::{
    Json,
    extract::{Request, State},
    http::{HeaderMap, HeaderValue, Method, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use uuid::Uuid;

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

#[derive(Clone, sqlx::FromRow)]
pub struct User {
    pub id: Uuid,
    pub name: String,
    pub username: String,
    pub role: String,
    pub area: String,
    pub branches: Vec<String>,
}

#[derive(Clone)]
pub struct Session {
    pub user: User,
    pub csrf: Uuid,
    pub hash: String,
}

impl User {
    pub fn admin(&self) -> bool {
        self.role == "admin"
    }

    pub fn area(&self, area: &str) -> ApiResult<()> {
        if AREAS.iter().any(|(code, _)| *code == area) && (self.admin() || self.area == area) {
            Ok(())
        } else {
            Err(forbidden())
        }
    }

    pub fn actor(&self, area: &str) -> hub::Actor {
        hub::Actor {
            id: self.id,
            area: area.into(),
            can_write: self.role != "employee",
            is_admin: self.admin(),
        }
    }
}

pub async fn seed(app: &App) -> Result<(), Box<dyn std::error::Error>> {
    let exists = sqlx::query_scalar::<_, i64>("SELECT count(*) FROM users")
        .fetch_one(&app.db)
        .await?;
    if exists > 0 {
        return Ok(());
    }
    let mut tx = app.db.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock(11429005)")
        .execute(&mut *tx)
        .await?;
    let hash = Argon2::default()
        .hash_password(b"SandboxDemo!2026", &SaltString::generate(&mut OsRng))
        .map_err(|_| "falha ao criar credenciais de demonstração")?
        .to_string();
    for (area, label) in AREAS {
        for role in ["employee", "keyuser"]
            .into_iter()
            .chain((["ti", "direcao"].contains(&area)).then_some("admin"))
        {
            let branches = if role == "admin" {
                vec!["01", "02", "03"]
            } else if area == "compras" {
                vec!["01", "02"]
            } else {
                vec!["01"]
            };
            sqlx::query(
                "INSERT INTO users(id,username,name,role,area,branches,password_hash)
                VALUES ($1,$2,$3,$4,$5,$6,$7) ON CONFLICT (username) DO NOTHING",
            )
            .bind(Uuid::new_v4())
            .bind(format!("{area}.{role}"))
            .bind(format!("Equipe de {label}"))
            .bind(role)
            .bind(area)
            .bind(branches)
            .bind(&hash)
            .execute(&mut *tx)
            .await?;
        }
    }
    tx.commit().await?;
    Ok(())
}

#[derive(Deserialize)]
pub struct Credentials {
    username: String,
    password: String,
}

pub async fn login(
    State(app): State<App>,
    headers: HeaderMap,
    Json(input): Json<Credentials>,
) -> ApiResult<Response> {
    let denied = || ApiError(StatusCode::UNAUTHORIZED, "Usuário ou senha inválidos.");
    check_origin(&headers, app.secure)?;
    if input.username.len() > 100 || input.password.len() > 200 {
        return Err(denied());
    }
    let fallback = sqlx::query_scalar::<_, String>("SELECT password_hash FROM users LIMIT 1")
        .fetch_one(&app.db)
        .await?;
    let lookup = sqlx::query_as::<_, (Uuid, String)>(
        "SELECT id,password_hash FROM users WHERE username=$1 AND active",
    )
    .bind(&input.username)
    .fetch_optional(&app.db)
    .await?;
    let hash = lookup
        .as_ref()
        .map(|(_, hash)| hash.clone())
        .unwrap_or(fallback);
    let valid = tokio::task::spawn_blocking(move || {
        PasswordHash::new(&hash).is_ok_and(|hash| {
            Argon2::default()
                .verify_password(input.password.as_bytes(), &hash)
                .is_ok()
        })
    })
    .await
    .unwrap_or(false);
    let (id, _) = lookup.filter(|_| valid).ok_or_else(denied)?;
    let token = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
    let csrf = Uuid::new_v4();
    let hash = hash_token(&token);
    let mut tx = app.db.begin().await?;
    if let Some(previous) = cookie_token(&headers) {
        sqlx::query("DELETE FROM sessions WHERE token_hash=$1")
            .bind(hash_token(previous))
            .execute(&mut *tx)
            .await?;
    }
    sqlx::query("DELETE FROM sessions WHERE expires_at < now()")
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO sessions(token_hash,user_id,csrf) VALUES ($1,$2,$3)")
        .bind(&hash)
        .bind(id)
        .bind(csrf)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    let session = load(&app, &hash).await?;
    let mut response = Json(profile(&app, &session)).into_response();
    response.headers_mut().insert(
        header::SET_COOKIE,
        session_cookie(&token, app.secure, 43200),
    );
    Ok(response)
}

pub async fn require(
    State(app): State<App>,
    mut request: Request,
    next: Next,
) -> ApiResult<Response> {
    let token = cookie_token(request.headers()).ok_or(ApiError(
        StatusCode::UNAUTHORIZED,
        "Entre com uma conta de demonstração.",
    ))?;
    let session = load(&app, &hash_token(token)).await?;
    if !matches!(
        *request.method(),
        Method::GET | Method::HEAD | Method::OPTIONS
    ) {
        check_origin(request.headers(), app.secure)?;
        let csrf = request
            .headers()
            .get("x-csrf-token")
            .and_then(|value| value.to_str().ok())
            .unwrap_or("");
        if !bool::from(csrf.as_bytes().ct_eq(session.csrf.to_string().as_bytes())) {
            return Err(forbidden());
        }
    }
    request
        .extensions_mut()
        .insert(session.user.actor(&session.user.area));
    request.extensions_mut().insert(session);
    let mut response = next.run(request).await;
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    Ok(response)
}

async fn load(app: &App, hash: &str) -> ApiResult<Session> {
    let csrf = sqlx::query_scalar::<_, Uuid>(
        "SELECT csrf FROM sessions WHERE token_hash=$1 AND expires_at>now()",
    )
    .bind(hash)
    .fetch_optional(&app.db)
    .await?;
    let user = sqlx::query_as::<_, User>("SELECT u.id,u.name,u.username,u.role,u.area,u.branches
        FROM users u JOIN sessions s ON s.user_id=u.id WHERE s.token_hash=$1 AND s.expires_at>now() AND u.active")
        .bind(hash).fetch_optional(&app.db).await?;
    let (Some(csrf), Some(mut user)) = (csrf, user) else {
        return Err(ApiError(
            StatusCode::UNAUTHORIZED,
            "Sessão expirada ou revogada.",
        ));
    };
    if user.role == "keyuser" {
        user.branches = crate::mirror::branches().await.map_err(|_| {
            ApiError(
                StatusCode::SERVICE_UNAVAILABLE,
                "Cadastro de filiais indisponível.",
            )
        })?;
    }
    Ok(Session {
        user,
        csrf,
        hash: hash.into(),
    })
}

fn cookie_token(headers: &HeaderMap) -> Option<&str> {
    headers
        .get(header::COOKIE)?
        .to_str()
        .ok()?
        .split(';')
        .find_map(|cookie| cookie.trim().strip_prefix("enterprise_session="))
        .filter(|token| token.len() == 64 && token.bytes().all(|byte| byte.is_ascii_hexdigit()))
}

fn check_origin(headers: &HeaderMap, secure: bool) -> ApiResult<()> {
    if headers
        .get("sec-fetch-site")
        .is_some_and(|v| v == "cross-site")
    {
        return Err(forbidden());
    }
    if let Some(origin) = headers.get(header::ORIGIN) {
        let base = crate::config("APP_URL", "http://localhost:8080");
        let host = headers
            .get(header::HOST)
            .and_then(|value| value.to_str().ok())
            .unwrap_or("");
        let local = host
            .parse::<std::net::SocketAddr>()
            .is_ok_and(|address| address.ip().is_loopback())
            || host == "localhost"
            || host
                .strip_prefix("localhost:")
                .is_some_and(|port| port.parse::<u16>().is_ok());
        let from_host = format!("{}://{host}", if secure { "https" } else { "http" });
        if origin != base.trim_end_matches('/') && !(local && origin == from_host.as_str()) {
            return Err(forbidden());
        }
    }
    Ok(())
}

fn hash_token(token: &str) -> String {
    format!("{:x}", Sha256::digest(token.as_bytes()))
}

fn session_cookie(token: &str, secure: bool, age: u32) -> HeaderValue {
    HeaderValue::from_str(&format!(
        "enterprise_session={token}; Path=/; HttpOnly; SameSite=Lax; Max-Age={age}{}",
        if secure { "; Secure" } else { "" }
    ))
    .expect("cookie fields are generated")
}

fn profile(app: &App, session: &Session) -> Value {
    let user = &session.user;
    let areas: Vec<_> = AREAS
        .iter()
        .filter(|(area, _)| user.area(area).is_ok())
        .map(|(area, _)| *area)
        .collect();
    json!({"id":user.id,"name":user.name,"username":user.username,"role":user.role,"area":user.area,
        "branches":user.branches,"areas":areas,"csrf":session.csrf,"mode":{"llm":app.llm_mode,"github":app.github_mode}})
}

pub async fn me(
    State(app): State<App>,
    axum::Extension(session): axum::Extension<Session>,
) -> Json<Value> {
    Json(profile(&app, &session))
}

pub async fn logout(
    State(app): State<App>,
    axum::Extension(session): axum::Extension<Session>,
) -> ApiResult<Response> {
    sqlx::query("DELETE FROM sessions WHERE token_hash=$1")
        .bind(session.hash)
        .execute(&app.db)
        .await?;
    let mut response = StatusCode::NO_CONTENT.into_response();
    response
        .headers_mut()
        .insert(header::SET_COOKIE, session_cookie("", app.secure, 0));
    Ok(response)
}
