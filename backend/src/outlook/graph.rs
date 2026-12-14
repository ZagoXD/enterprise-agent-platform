use crate::{ApiError, ApiResult, App, config, memory_context};
use axum::http::StatusCode;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use chrono::Utc;
use reqwest::{StatusCode as GraphStatus, Url};
use ring::{
    aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey},
    rand::{SecureRandom, SystemRandom},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{sync::OnceLock, time::Duration};
use uuid::Uuid;

use super::{Link, Message, SendDraft, unavailable};

const SCOPES: &str = "https://graph.microsoft.com/User.Read https://graph.microsoft.com/Mail.Read https://graph.microsoft.com/Mail.Send offline_access";
const GRAPH: &str = "https://graph.microsoft.com/v1.0/";
const RECONNECT: ApiError = ApiError(
    StatusCode::CONFLICT,
    "Reconecte o Outlook nos Vínculos para continuar.",
);

pub(super) struct Config {
    client_id: Uuid,
    authority: String,
    redirect_uri: Url,
    allowed_mailbox: String,
    client_secret: Option<String>,
}

impl Config {
    pub(super) fn load() -> ApiResult<Self> {
        let invalid = |message| ApiError(StatusCode::SERVICE_UNAVAILABLE, message);
        let authority = config("OUTLOOK_AUTHORITY", "consumers");
        if authority != "consumers" && Uuid::parse_str(&authority).is_err() {
            return Err(invalid(
                "Use consumers ou o ID do tenant em OUTLOOK_AUTHORITY.",
            ));
        }
        let origin = || invalid("APP_URL deve usar HTTPS ou HTTP em localhost.");
        let mut redirect_uri =
            Url::parse(&config("APP_URL", "http://localhost:8080")).map_err(|_| origin())?;
        let local = matches!(
            redirect_uri.host_str(),
            Some("localhost" | "127.0.0.1" | "[::1]")
        );
        if !(redirect_uri.scheme() == "https" || (local && redirect_uri.scheme() == "http"))
            || !redirect_uri.username().is_empty()
            || redirect_uri.password().is_some()
        {
            return Err(origin());
        }
        redirect_uri.set_path("/api/outlook/callback");
        redirect_uri.set_query(None);
        redirect_uri.set_fragment(None);
        key("graph").map_err(|_| {
            invalid("OUTLOOK_TOKEN_KEY deve ter 32 bytes em Base64 URL sem padding.")
        })?;
        let client_secret = std::env::var("OUTLOOK_CLIENT_SECRET")
            .ok()
            .filter(|s| !s.is_empty());
        if !local && client_secret.is_none() {
            return Err(invalid(
                "Configure OUTLOOK_CLIENT_SECRET para o callback HTTPS externo.",
            ));
        }
        Ok(Self {
            client_id: config("OUTLOOK_CLIENT_ID", "")
                .parse::<Uuid>()
                .ok()
                .filter(|id| !id.is_nil())
                .ok_or_else(|| {
                    invalid("OUTLOOK_CLIENT_ID deve ser o ID de aplicativo do Entra.")
                })?,
            authority,
            redirect_uri,
            allowed_mailbox: super::mailbox(&config("OUTLOOK_ALLOWED_EMAIL", ""))
                .ok_or_else(|| invalid("Configure o e-mail do piloto em OUTLOOK_ALLOWED_EMAIL."))?,
            client_secret,
        })
    }

    pub(super) fn authorize(&self, state: &str, verifier: &str) -> ApiResult<Url> {
        let mut url = self.endpoint("authorize")?;
        url.query_pairs_mut()
            .append_pair("client_id", &self.client_id.to_string())
            .append_pair("response_type", "code")
            .append_pair("response_mode", "query")
            .append_pair("prompt", "select_account")
            .append_pair("redirect_uri", self.redirect_uri.as_str())
            .append_pair("scope", SCOPES)
            .append_pair("state", state)
            .append_pair("code_challenge_method", "S256")
            .append_pair(
                "code_challenge",
                &URL_SAFE_NO_PAD.encode(Sha256::digest(verifier)),
            )
            .append_pair("login_hint", &self.allowed_mailbox);
        Ok(url)
    }

    fn endpoint(&self, name: &str) -> ApiResult<Url> {
        Url::parse(&format!(
            "https://login.microsoftonline.com/{}/oauth2/v2.0/{name}",
            self.authority
        ))
        .map_err(|_| unavailable())
    }

    async fn exchange(&self, app: &App, fields: &[(&str, &str)]) -> ApiResult<TokenReply> {
        let client_id = self.client_id.to_string();
        let mut params = vec![("client_id", client_id.as_str()), ("scope", SCOPES)];
        params.extend_from_slice(fields);
        if let Some(secret) = &self.client_secret {
            params.push(("client_secret", secret));
        }
        let result = app
            .http
            .post(self.endpoint("token")?)
            .timeout(Duration::from_secs(15))
            .form(&params)
            .send()
            .await
            .map_err(|_| unavailable())?;
        if !result.status().is_success() {
            tracing::warn!(
                status = result.status().as_u16(),
                "Microsoft recusou o token do Outlook"
            );
            return Err(RECONNECT);
        }
        result.json().await.map_err(|_| unavailable())
    }

    pub(super) async fn complete(&self, app: &App, code: &str, verifier: &str) -> ApiResult<Token> {
        let result = self
            .exchange(
                app,
                &[
                    ("grant_type", "authorization_code"),
                    ("code", code),
                    ("redirect_uri", self.redirect_uri.as_str()),
                    ("code_verifier", verifier),
                ],
            )
            .await?;
        let token = result.into_credentials(None)?;
        let mut url = graph_url(&["me"])?;
        url.query_pairs_mut()
            .append_pair("$select", "mail,userPrincipalName");
        let me = graph_get(app, url, &token.access).await?;
        if !["mail", "userPrincipalName"].iter().any(|key| {
            me[*key]
                .as_str()
                .is_some_and(|value| value.eq_ignore_ascii_case(&self.allowed_mailbox))
        }) {
            return Err(ApiError(
                StatusCode::FORBIDDEN,
                "Use a conta Microsoft autorizada para este piloto.",
            ));
        }
        Ok(token)
    }

    pub(super) fn mailbox(&self) -> &str {
        &self.allowed_mailbox
    }

    pub(super) fn callback(&self) -> &Url {
        &self.redirect_uri
    }
}

#[derive(Deserialize)]
struct TokenReply {
    access_token: String,
    refresh_token: Option<String>,
    expires_in: i64,
}

impl TokenReply {
    fn into_credentials(self, previous: Option<String>) -> ApiResult<Token> {
        let refresh = self.refresh_token.or(previous).ok_or(RECONNECT)?;
        if self.access_token.is_empty() || refresh.is_empty() || self.expires_in <= 0 {
            return Err(RECONNECT);
        }
        Ok(Token {
            access: self.access_token,
            refresh,
            expires_at: Utc::now().timestamp() + self.expires_in.min(86400),
        })
    }
}

#[derive(Serialize, Deserialize)]
pub(super) struct Token {
    access: String,
    refresh: String,
    expires_at: i64,
}

pub(super) fn random() -> ApiResult<[u8; 32]> {
    let mut bytes = [0; 32];
    SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|_| unavailable())?;
    Ok(bytes)
}

fn key(mode: &str) -> ApiResult<LessSafeKey> {
    static MOCK_KEY: OnceLock<[u8; 32]> = OnceLock::new();
    let bytes = if mode == "mock" {
        if MOCK_KEY.get().is_none() {
            let _ = MOCK_KEY.set(random()?);
        }
        *MOCK_KEY.get().ok_or_else(unavailable)?
    } else {
        URL_SAFE_NO_PAD
            .decode(config("OUTLOOK_TOKEN_KEY", ""))
            .ok()
            .and_then(|key| key.try_into().ok())
            .ok_or_else(unavailable)?
    };
    UnboundKey::new(&AES_256_GCM, &bytes)
        .map(LessSafeKey::new)
        .map_err(|_| unavailable())
}

pub(super) fn seal<T: Serialize>(mode: &str, id: Uuid, value: &T) -> ApiResult<Vec<u8>> {
    let mut payload = serde_json::to_vec(value).map_err(|_| unavailable())?;
    let nonce: [u8; 12] = random()?[..12].try_into().map_err(|_| unavailable())?;
    key(mode)?
        .seal_in_place_append_tag(
            Nonce::assume_unique_for_key(nonce),
            Aad::from(id.as_bytes()),
            &mut payload,
        )
        .map_err(|_| unavailable())?;
    Ok([nonce.as_slice(), &payload].concat())
}

pub(super) fn open<T: serde::de::DeserializeOwned>(
    mode: &str,
    id: Uuid,
    sealed: &[u8],
) -> ApiResult<T> {
    let (nonce, payload) = sealed.split_at_checked(12).ok_or(RECONNECT)?;
    let mut payload = payload.to_vec();
    let decoded = key(mode)?
        .open_in_place(
            Nonce::try_assume_unique_for_key(nonce).map_err(|_| RECONNECT)?,
            Aad::from(id.as_bytes()),
            &mut payload,
        )
        .map_err(|_| RECONNECT)?;
    serde_json::from_slice(decoded).map_err(|_| RECONNECT)
}

async fn access(app: &App, link: &Link) -> ApiResult<String> {
    let mut tx = app.db.begin().await?;
    let ciphertext: Vec<u8> = sqlx::query_scalar(
        "SELECT credentials FROM outlook_links WHERE id=$1 AND provider='graph' FOR UPDATE",
    )
    .bind(link.id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(RECONNECT)?;
    let mut token: Token = open("graph", link.id, &ciphertext)?;
    if token.expires_at <= Utc::now().timestamp() + 60 {
        let reply = Config::load()?
            .exchange(
                app,
                &[
                    ("grant_type", "refresh_token"),
                    ("refresh_token", &token.refresh),
                ],
            )
            .await?;
        token = reply.into_credentials(Some(token.refresh))?;
        sqlx::query("UPDATE outlook_links SET credentials=$2 WHERE id=$1")
            .bind(link.id)
            .bind(seal("graph", link.id, &token)?)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(token.access)
}

fn graph_url(parts: &[&str]) -> ApiResult<Url> {
    let mut url = Url::parse(GRAPH).map_err(|_| unavailable())?;
    url.path_segments_mut()
        .map_err(|_| unavailable())?
        .pop_if_empty()
        .extend(parts);
    Ok(url)
}

fn graph_error(status: GraphStatus) -> ApiError {
    match status {
        GraphStatus::UNAUTHORIZED | GraphStatus::FORBIDDEN => RECONNECT,
        GraphStatus::NOT_FOUND => crate::missing(),
        GraphStatus::TOO_MANY_REQUESTS => ApiError(
            StatusCode::TOO_MANY_REQUESTS,
            "O Outlook limitou as consultas. Tente em instantes.",
        ),
        _ => unavailable(),
    }
}

async fn graph_get(app: &App, url: Url, token: &str) -> ApiResult<Value> {
    let response = app
        .http
        .get(url)
        .bearer_auth(token)
        .timeout(Duration::from_secs(15))
        .header("Prefer", "outlook.body-content-type=\"text\"")
        .send()
        .await
        .map_err(|_| unavailable())?;
    if !response.status().is_success() {
        return Err(graph_error(response.status()));
    }
    response.json().await.map_err(|_| unavailable())
}

const FIELDS: &str = "id,subject,from,toRecipients,replyTo,receivedDateTime,isRead,bodyPreview";

fn message(value: &Value) -> Option<Message> {
    let text = |key| value[key].as_str().unwrap_or("").to_owned();
    let address = |field: &Value| {
        field["emailAddress"]["address"]
            .as_str()
            .and_then(super::mailbox)
    };
    let reply_to = value["replyTo"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(address)
        .collect::<Vec<_>>();
    let recipients = value["toRecipients"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(address)
        .collect();
    let from = address(&value["from"]).unwrap_or_default();
    let body = if value["body"]["contentType"]
        .as_str()
        .is_some_and(|kind| kind.eq_ignore_ascii_case("text"))
    {
        value["body"]["content"].as_str().unwrap_or("")
    } else {
        value["bodyPreview"].as_str().unwrap_or("")
    };
    Some(Message {
        id: value["id"].as_str()?.into(),
        subject: text("subject"),
        from,
        sender_name: memory_context::clipped(
            value["from"]["emailAddress"]["name"].as_str().unwrap_or(""),
            240,
        )
        .into(),
        recipients,
        reply_to,
        received_at: text("receivedDateTime"),
        read: value["isRead"].as_bool().unwrap_or(false),
        body: memory_context::clipped(body, 4500).into(),
    })
}

pub(super) async fn messages(
    app: &App,
    link: &Link,
    sent: bool,
    unread: bool,
    limit: u8,
) -> ApiResult<Vec<Message>> {
    let folder = if sent { "sentitems" } else { "inbox" };
    let mut url = graph_url(&["me", "mailFolders", folder, "messages"])?;
    url.query_pairs_mut()
        .append_pair("$top", &limit.to_string())
        .append_pair("$select", FIELDS);
    if unread && !sent {
        url.query_pairs_mut()
            .append_pair("$filter", "isRead eq false");
    } else {
        url.query_pairs_mut().append_pair(
            "$orderby",
            if sent {
                "sentDateTime desc"
            } else {
                "receivedDateTime desc"
            },
        );
    }
    let result = graph_get(app, url, &access(app, link).await?).await?;
    Ok(result["value"]
        .as_array()
        .ok_or_else(unavailable)?
        .iter()
        .filter_map(message)
        .collect())
}

pub(super) async fn read(app: &App, link: &Link, id: &str) -> ApiResult<Message> {
    let mut url = graph_url(&["me", "messages", id])?;
    url.query_pairs_mut()
        .append_pair("$select", &format!("{FIELDS},body"));
    message(&graph_get(app, url, &access(app, link).await?).await?).ok_or_else(unavailable)
}

pub(super) async fn search(
    app: &App,
    link: &Link,
    field: &str,
    query: &str,
) -> ApiResult<Vec<Message>> {
    let mut url = graph_url(&["me", "mailFolders", "inbox", "messages"])?;
    url.query_pairs_mut()
        .append_pair("$top", "20")
        .append_pair("$select", FIELDS)
        .append_pair("$search", &format!("\"{field}:{query}\""));
    let result = graph_get(app, url, &access(app, link).await?).await?;
    Ok(result["value"]
        .as_array()
        .ok_or_else(unavailable)?
        .iter()
        .filter_map(message)
        .collect())
}

pub(super) async fn send(app: &App, token: &str, draft: &SendDraft, body: &str) -> ApiResult<()> {
    let (url, payload) = if let Some(id) = &draft.reply_to {
        (
            graph_url(&["me", "messages", id, "reply"])?,
            json!({"comment":body}),
        )
    } else {
        (
            graph_url(&["me", "sendMail"])?,
            json!({"message":{"subject":draft.subject,"body":{"contentType":"Text","content":body},
           "toRecipients":draft.recipients.iter().map(|email|json!({"emailAddress":{"address":email}})).collect::<Vec<_>>()}}),
        )
    };
    let response = app
        .http
        .post(url)
        .bearer_auth(token)
        .timeout(Duration::from_secs(15))
        .json(&payload)
        .send()
        .await
        .map_err(|_| {
            ApiError(
                StatusCode::GATEWAY_TIMEOUT,
                "O resultado é incerto. Confira Itens Enviados antes de preparar outra mensagem.",
            )
        })?;
    match response.status() {
        GraphStatus::ACCEPTED => Ok(()),
        status if status.is_server_error() => Err(ApiError(
            StatusCode::GATEWAY_TIMEOUT,
            "O resultado é incerto. Confira Itens Enviados antes de preparar outra mensagem.",
        )),
        status => Err(graph_error(status)),
    }
}

pub(super) async fn sender(app: &App, link: &Link) -> ApiResult<String> {
    access(app, link).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn credentials_are_bound_and_authenticated() {
        let id = Uuid::new_v4();
        let value = "proof";
        let mut sealed = seal("mock", id, &value).unwrap();
        assert_eq!(open::<String>("mock", id, &sealed).unwrap(), value);
        assert!(open::<String>("mock", Uuid::new_v4(), &sealed).is_err());
        sealed[12] ^= 1;
        assert!(open::<String>("mock", id, &sealed).is_err());
    }

    #[test]
    fn authorization_uses_the_consumer_endpoint_and_pkce() {
        let config = Config {
            client_id: Uuid::new_v4(),
            authority: "consumers".into(),
            redirect_uri: Url::parse("http://localhost:8080/api/outlook/callback").unwrap(),
            allowed_mailbox: "piloto@example.test".into(),
            client_secret: Some("never-in-browser".into()),
        };
        let request = config
            .authorize(
                "state-for-this-session",
                "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk",
            )
            .unwrap();
        assert_eq!(request.host_str(), Some("login.microsoftonline.com"));
        assert_eq!(request.path(), "/consumers/oauth2/v2.0/authorize");
        let query: std::collections::HashMap<_, _> = request.query_pairs().collect();
        assert_eq!(query["response_type"], "code");
        assert_eq!(query["redirect_uri"], config.callback().as_str());
        assert_eq!(query["code_challenge_method"], "S256");
        assert_eq!(
            query["code_challenge"],
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
        assert_eq!(query["state"], "state-for-this-session");
        assert_eq!(query["scope"], SCOPES);
        assert!(!query.contains_key("client_secret"));
        assert!(!query.contains_key("code_verifier"));
    }
}
