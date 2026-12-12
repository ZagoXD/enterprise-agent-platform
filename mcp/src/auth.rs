use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use sha2::Sha256;

type TokenMac = Hmac<Sha256>;
const AUDIENCE: &[u8] = b"enterprise-mcp/v1/";

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Identity {
    pub user_id: String,
    pub area: String,
    pub branches: Vec<String>,
    #[serde(default)]
    pub all_read_tools: bool,
    pub exp: i64,
}

pub fn issue_token(secret: &str, identity: &Identity) -> String {
    let payload =
        URL_SAFE_NO_PAD.encode(serde_json::to_vec(identity).expect("identity serializes"));
    let signature = URL_SAFE_NO_PAD.encode(new_mac(secret, &payload).finalize().into_bytes());
    format!("{payload}.{signature}")
}

fn new_mac(secret: &str, payload: &str) -> TokenMac {
    let mut mac = TokenMac::new_from_slice(secret.as_bytes()).expect("HMAC accepts any key size");
    mac.update(AUDIENCE);
    mac.update(payload.as_bytes());
    mac
}

pub(crate) fn verify(secret: &str, token: &str, now: i64) -> Option<Identity> {
    if token.len() > 4096 {
        return None;
    }
    let (payload, signature) = token.split_once('.')?;
    let signature = URL_SAFE_NO_PAD.decode(signature).ok()?;
    new_mac(secret, payload).verify_slice(&signature).ok()?;
    let payload = URL_SAFE_NO_PAD.decode(payload).ok()?;
    let identity: Identity = serde_json::from_slice(&payload).ok()?;
    let valid_scope = identity.branches.len() <= 100
        && identity.branches.iter().all(|value| valid_branch_id(value))
        && matches!(
            identity.area.as_str(),
            "direcao"
                | "rh"
                | "ti"
                | "comercial"
                | "marketing"
                | "pricing"
                | "faturamento"
                | "financeiro"
                | "fiscal"
                | "contabilidade"
                | "compras"
                | "supply"
                | "comex"
                | "logistica"
                | "qualidade"
        );
    let valid_user = !identity.user_id.is_empty()
        && identity.user_id.len() <= 128
        && !identity.user_id.chars().any(char::is_control);
    (identity.exp > now && identity.exp <= now + 120 && valid_scope && valid_user)
        .then_some(identity)
}

pub(crate) fn valid_branch_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 16
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_authentic_unexpired_tokens_are_accepted() {
        let identity = Identity {
            user_id: "demo-user".into(),
            area: "comercial".into(),
            branches: vec!["01".into()],
            all_read_tools: false,
            exp: 200,
        };
        let signed = issue_token("private", &identity);
        assert!(verify("private", &signed, 199).is_some());
        assert!(verify("different", &signed, 199).is_none());
        assert!(verify("private", &signed, 200).is_none());
        assert!(verify("private", &signed, 79).is_none());
        let tampered_identity = Identity {
            area: "ti".into(),
            ..identity
        };
        let tampered = format!(
            "{}.{}",
            issue_token("wrong", &tampered_identity)
                .split_once('.')
                .unwrap()
                .0,
            signed.split_once('.').unwrap().1
        );
        assert!(verify("private", &tampered, 199).is_none());
    }
}
