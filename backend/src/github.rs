use crate::{config, hub};
use base64::{Engine, engine::general_purpose::STANDARD};
use chrono::Utc;
use jsonwebtoken::{Algorithm, EncodingKey, Header, encode};
use reqwest::{Client, Method, StatusCode};
use serde::Serialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use std::time::Duration;

const API: &str = "https://api.github.com";

struct Gateway {
    client: Client,
    endpoint: String,
    owner: String,
    repo: String,
    base: String,
    token: String,
    check: String,
}

#[derive(Serialize)]
struct Claims {
    iat: i64,
    exp: i64,
    iss: String,
}

fn slug(value: &str) -> bool {
    !value.is_empty()
        && value.bytes().all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, b'-' | b'_' | b'.')
        })
        && !matches!(value, "." | "..")
}

impl Gateway {
    async fn connect() -> Result<Self, String> {
        let owner = config("GITHUB_OWNER", "");
        let repo = config("GITHUB_REPO", "");
        let base = config("GITHUB_BASE_BRANCH", "main");
        let app = config("GITHUB_APP_ID", "");
        let installation = config("GITHUB_INSTALLATION_ID", "");
        if !slug(&owner)
            || !slug(&repo)
            || base != "main"
            || app.parse::<u64>().is_err()
            || installation.parse::<u64>().is_err()
        {
            return Err("Defina repositório, branch main e IDs da GitHub App.".into());
        }
        let private = tokio::fs::read(config(
            "GITHUB_PRIVATE_KEY_PATH",
            "/run/secrets/github-app.pem",
        ))
        .await
        .map_err(|_| "PEM da GitHub App inacessível.".to_owned())?;
        let key =
            EncodingKey::from_rsa_pem(&private).map_err(|_| "PEM GitHub inválido.".to_owned())?;
        let now = Utc::now().timestamp();
        let jwt = encode(
            &Header::new(Algorithm::RS256),
            &Claims {
                iat: now - 60,
                exp: now + 480,
                iss: app,
            },
            &key,
        )
        .map_err(|_| "Falha ao assinar JWT.".to_owned())?;
        let client = Client::builder()
            .user_agent("enterprise-agent-sandbox")
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(12))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|_| "Cliente GitHub inválido.".to_owned())?;
        let response=client.post(format!("{API}/app/installations/{installation}/access_tokens"))
            .bearer_auth(jwt).header("X-GitHub-Api-Version","2026-03-10")
            .json(&json!({"repositories":[repo],"permissions":{"contents":"write","pull_requests":"write","checks":"read","actions":"read"}}))
            .send().await.map_err(|_|"GitHub App indisponível.".to_owned())?;
        let status = response.status();
        if !status.is_success() {
            return Err(format!(
                "Token de instalação GitHub HTTP {}.",
                status.as_u16()
            ));
        }
        let payload: Value = response
            .json()
            .await
            .map_err(|_| "Resposta GitHub inválida.".to_owned())?;
        let token = payload["token"]
            .as_str()
            .ok_or("Token de instalação ausente.")?
            .to_owned();
        let check = config("GITHUB_REQUIRED_CHECK", "verify");
        if !slug(&check) {
            return Err("Nome do check inválido.".into());
        }
        Ok(Self {
            client,
            endpoint: API.into(),
            owner,
            repo,
            base,
            token,
            check,
        })
    }

    async fn call(
        &self,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> Result<(StatusCode, Value), String> {
        let mut request = self
            .client
            .request(
                method,
                format!(
                    "{}/repos/{}/{}{}",
                    self.endpoint, self.owner, self.repo, path
                ),
            )
            .bearer_auth(&self.token)
            .header("Accept", "application/vnd.github+json")
            .header("X-GitHub-Api-Version", "2026-03-10");
        if let Some(body) = body {
            request = request.json(&body);
        }
        let response = request
            .send()
            .await
            .map_err(|_| "Indisponibilidade HTTP GitHub.".to_owned())?;
        let status = response.status();
        let value = response.json().await.unwrap_or(Value::Null);
        Ok((status, value))
    }

    async fn get(&self, path: &str) -> Result<Value, String> {
        let (status, data) = self.call(Method::GET, path, None).await?;
        if !status.is_success() {
            return Err(format!(
                "GitHub retornou HTTP {} em {path}.",
                status.as_u16()
            ));
        }
        Ok(data)
    }

    async fn branch(&self) -> Result<Value, String> {
        self.get(&format!("/branches/{}", self.base)).await
    }

    async fn merged_commit(&self, number: u64, pr: &Value) -> Result<String, String> {
        if let Ok(value) = sha(pr, "merge_commit_sha") {
            return Ok(value.to_owned());
        }
        // The current API version reports the commit on the GitHub-generated merge event.
        for page in 1..=10 {
            let events = self
                .get(&format!("/issues/{number}/events?per_page=100&page={page}"))
                .await?;
            let events = events.as_array().ok_or("Eventos do PR inválidos.")?;
            if let Some(commit) = events
                .iter()
                .rev()
                .filter(|event| event["event"] == "merged")
                .find_map(|event| sha(event, "commit_id").ok())
            {
                return Ok(commit.to_owned());
            }
            if events.len() < 100 {
                break;
            }
        }
        Err("Evento GitHub de integração ainda indisponível.".into())
    }

    async fn protection(&self) -> Result<bool, String> {
        let branch = self.branch().await?;
        if branch["protected"] != true {
            return Ok(false);
        }
        let rules = self.get(&format!("/rules/branches/{}", self.base)).await?;
        let has_checks = rules.as_array().into_iter().flatten().any(|rule| {
            rule["type"] == "required_status_checks"
                && rule["parameters"]["strict_required_status_checks_policy"] == true
                && rule["parameters"]["required_status_checks"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .any(|check| check["context"] == self.check)
        });
        let has_pr = rules
            .as_array()
            .into_iter()
            .flatten()
            .any(|rule| rule["type"] == "pull_request");
        Ok(has_checks && has_pr)
    }

    async fn checks(&self, sha: &str, event: &str) -> Result<Check, String> {
        if !valid_sha(sha) {
            return Ok(Check::Failed);
        }
        let runs = self
            .get(&format!(
                "/actions/workflows/ci.yml/runs?head_sha={sha}&event={event}&per_page=10"
            ))
            .await?;
        let Some(run) = runs["workflow_runs"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|run| run["head_sha"] == sha && run["event"] == event)
        else {
            return Ok(Check::Pending);
        };
        if run["status"] != "completed" {
            return Ok(Check::Pending);
        }
        if run["conclusion"] != "success" {
            return Ok(Check::Failed);
        }
        let run_id = run["id"].as_u64().ok_or("Execução CI inválida.")?;
        let attempt = run["run_attempt"]
            .as_u64()
            .ok_or("Tentativa CI inválida.")?;
        let jobs = self
            .get(&format!(
                "/actions/runs/{run_id}/attempts/{attempt}/jobs?per_page=100"
            ))
            .await?;
        let authorized = jobs["jobs"].as_array().into_iter().flatten().any(|job| {
            job["name"] == self.check && job["head_sha"] == sha && job["conclusion"] == "success"
        });
        Ok(if authorized {
            Check::Passed
        } else {
            Check::Failed
        })
    }
}

#[derive(Debug, PartialEq)]
enum Check {
    Pending,
    Passed,
    Failed,
}

fn valid_sha(value: &str) -> bool {
    value.len() == 40 && value.bytes().all(|character| character.is_ascii_hexdigit())
}

fn sha<'a>(value: &'a Value, key: &str) -> Result<&'a str, String> {
    value[key]
        .as_str()
        .filter(|sha| valid_sha(sha))
        .ok_or_else(|| format!("SHA GitHub inválido ou ausente em {key}."))
}

fn approved(task: &Value) -> Option<(&str, &str, &str)> {
    let branch = task["branch"].as_str()?;
    if branch != hub::task_branch(task)? {
        return None;
    }
    let artifact = &task["artifact"];
    if task["kind"] == crate::generated::KIND {
        let path = crate::generated::publishable_path(task)?;
        return (task["mode"] == "real" && task["qa_hash"] == artifact["sha256"]).then(|| {
            (
                branch,
                path,
                artifact["content"].as_str().unwrap_or_default(),
            )
        });
    }
    let (area, name, content) = match task["kind"].as_str()? {
        "invoice_dashboard" => (
            "comercial",
            "portal/src/modules/comercial/agent-feature.tsx",
            "import { InvoiceDashboard } from '../Invoices'\n\nexport default function AgentFeature() {\n  return <InvoiceDashboard refresh={30} />\n}\n",
        ),
        "purchase_export" => (
            "compras",
            "portal/src/modules/compras/agent-feature.json",
            "{\"schema_version\":1,\"kind\":\"purchase_export\"}\n",
        ),
        _ => return None,
    };
    let digest = format!("{:x}", Sha256::digest(content));
    (task["area"] == area
        && artifact["path"] == name
        && artifact["content"] == content
        && artifact["sha256"] == digest
        && task["qa_hash"] == digest)
        .then_some((branch, name, content))
}

pub async fn preflight() -> Result<(), String> {
    let gateway = Gateway::connect().await?;
    if !gateway.protection().await? {
        return Err("Configure ruleset da main com PR obrigatório e o check esperado.".into());
    }
    gateway.get("/actions/workflows/ci.yml").await?;
    println!(
        "GitHub App e proteção consultadas para {}/{}.",
        gateway.owner, gateway.repo
    );
    Ok(())
}

pub async fn step(pool: &PgPool, profile: &str, task: Value) -> Result<Value, String> {
    let Some((branch, path, content)) = approved(&task) else {
        return Ok(blocked("Artefato fora do escopo ou com hash divergente."));
    };
    let gateway = Gateway::connect().await?;
    if profile == "merge" {
        return merge(pool, &gateway, &task, branch, path, content).await;
    }
    if !gateway.protection().await? {
        return Ok(blocked("Ruleset obrigatório indisponível."));
    }
    let current = gateway.branch().await?;
    let base = sha(&current["commit"], "sha")?;
    if task["kind"] == crate::generated::KIND {
        let (status, marker) = gateway
            .call(
                Method::GET,
                &format!("/contents/portal/extensions/README.md?ref={base}"),
                None,
            )
            .await?;
        if status == StatusCode::NOT_FOUND {
            return Ok(blocked(
                "A main ainda não contém o suporte às extensões geradas.",
            ));
        }
        if !status.is_success() || marker["type"] != "file" {
            return Err("Falha ao confirmar o suporte na branch base.".into());
        }
    }
    if task["base_sha"]
        .as_str()
        .is_some_and(|recorded| recorded != base)
    {
        if task["kind"] == crate::generated::KIND && task["pr_number"].is_u64() {
            return replace_base(pool, &gateway, &task, "ci").await;
        }
        return Ok(blocked("Main alterada, uma revisão é necessária."));
    }
    let reference = format!("/git/ref/heads/{branch}");
    let (status, mut head_ref) = gateway.call(Method::GET, &reference, None).await?;
    if status == StatusCode::NOT_FOUND {
        if !hub::authorize_gateway(pool, &task, "ci").await {
            return Ok(blocked("Publicação revogada."));
        }
        let (status, _) = gateway
            .call(
                Method::POST,
                "/git/refs",
                Some(json!({"ref":format!("refs/heads/{branch}"),"sha":base})),
            )
            .await?;
        if !status.is_success() && status.as_u16() != 422 {
            return Err("Falha ao registrar branch.".into());
        }
        head_ref = gateway.get(&reference).await?;
    } else if !status.is_success() {
        return Err("Falha ao consultar branch da tarefa.".into());
    }
    let mut head = sha(&head_ref["object"], "sha")?.to_owned();
    if head == base {
        let (file_status, base_file) = gateway
            .call(Method::GET, &format!("/contents/{path}?ref={base}"), None)
            .await?;
        if file_status.is_success() {
            let encoded = base_file["content"]
                .as_str()
                .unwrap_or("")
                .replace('\n', "");
            if STANDARD
                .decode(encoded)
                .is_ok_and(|bytes| bytes == content.as_bytes())
            {
                return Ok(blocked("A funcionalidade já está na main."));
            }
        } else if file_status != StatusCode::NOT_FOUND {
            return Err("Falha ao consultar o arquivo base.".into());
        }
        // Build against an immutable tree and update the task branch without force.
        let ancestor = gateway.get(&format!("/git/commits/{base}")).await?;
        let tree = sha(&ancestor["tree"], "sha")?;
        if !hub::authorize_gateway(pool, &task, "ci").await {
            return Ok(blocked("Publicação revogada."));
        }
        let (state, new_tree) = gateway
            .call(
                Method::POST,
                "/git/trees",
                Some(json!({"base_tree":tree,
            "tree":[{"path":path,"mode":"100644","type":"blob","content":content}]})),
            )
            .await?;
        if !state.is_success() {
            return Err("Falha ao preparar árvore.".into());
        }
        let tree_sha = sha(&new_tree, "sha")?;
        if !hub::authorize_gateway(pool, &task, "ci").await {
            return Ok(blocked("Publicação revogada."));
        }
        let id = task["id"].as_str().unwrap_or_default();
        let (state, new_commit) = gateway
            .call(
                Method::POST,
                "/git/commits",
                Some(
                    json!({"message":format!("Ativa extensão aprovada da tarefa {id}"),
            "tree":tree_sha,"parents":[base]}),
                ),
            )
            .await?;
        if !state.is_success() {
            return Err("Falha ao preparar commit.".into());
        }
        head = sha(&new_commit, "sha")?.to_owned();
        if !hub::authorize_gateway(pool, &task, "ci").await {
            return Ok(blocked("Publicação revogada."));
        }
        let (state, _) = gateway
            .call(
                Method::PATCH,
                &format!("/git/refs/heads/{branch}"),
                Some(json!({"sha":head,"force":false})),
            )
            .await?;
        if !state.is_success() {
            return Err("Referência da branch divergiu.".into());
        }
    }
    if task["head_sha"]
        .as_str()
        .is_some_and(|recorded| recorded != head)
        || !verify_commit(&gateway, base, &head, path, content).await?
    {
        return Ok(blocked("Commit diverge do manifesto aprovado."));
    }
    let qualified = format!("{}:{branch}", gateway.owner);
    let pr_list = gateway
        .get(&format!(
            "/pulls?head={qualified}&base={}&state=all&per_page=5",
            gateway.base
        ))
        .await?;
    let pr = if let Some(pr) = pr_list.as_array().and_then(|prs| prs.first()) {
        pr.clone()
    } else {
        if !hub::authorize_gateway(pool, &task, "ci").await {
            return Ok(blocked("Publicação revogada."));
        }
        let id = task["id"].as_str().unwrap_or_default();
        let (state,pr)=gateway.call(Method::POST,"/pulls",Some(json!({"title":format!("{} · extensão {}",task["code"].as_str().unwrap_or("Okubo"), &id.chars().take(8).collect::<String>()),
            "head":branch,"base":gateway.base,"draft":false,"body":format!("Tarefa {id}.\n\nArquivo aprovado: {path}\n\nSHA-256 revisado por QA: {}",task["qa_hash"])}))).await?;
        if !state.is_success() {
            return Err("PR indisponível. A próxima consulta fará a reconciliação.".into());
        }
        pr
    };
    if !valid_pr(&gateway, &pr, branch, &head) || pr["draft"] == true {
        return Ok(blocked("PR em rascunho ou fora do escopo."));
    }
    let result = gateway.checks(&head, "pull_request").await?;
    if result == Check::Failed
        && task["kind"] == crate::generated::KIND
        && pr["merged_at"].is_null()
    {
        if pr["state"] == "open" {
            if !hub::authorize_gateway(pool, &task, "ci").await {
                return Ok(blocked("Publicação revogada."));
            }
            let number = pr["number"].as_u64().ok_or("PR sem número.")?;
            let (status, closed) = gateway
                .call(
                    Method::PATCH,
                    &format!("/pulls/{number}"),
                    Some(json!({"state":"closed"})),
                )
                .await?;
            if !status.is_success() || closed["state"] != "closed" || !closed["merged_at"].is_null()
            {
                return Err("Não foi possível encerrar o PR reprovado.".into());
            }
        }
        return Ok(json!({"state":"rework","base_sha":base,"head_sha":head,
            "pr_number":pr["number"],"pr_url":pr["html_url"],
            "details":{"check":gateway.check,"reason":"O CI do PR reprovou o arquivo da extensão.","head_sha":head}}));
    }
    if pr["state"] != "open" {
        return Ok(blocked("O PR da tarefa foi fechado."));
    }
    Ok(
        json!({"state":match result {Check::Pending=>"pending",Check::Passed=>"passed",Check::Failed=>"failed"},
        "base_sha":base,"head_sha":head,"pr_number":pr["number"],"pr_url":pr["html_url"],
        "details":{"check":gateway.check,"workflow":"ci.yml","mode":"real","head_sha":head}}),
    )
}

async fn verify_commit(
    gateway: &Gateway,
    base: &str,
    head: &str,
    path: &str,
    content: &str,
) -> Result<bool, String> {
    let commit = gateway
        .get(&format!("/commits/{head}?per_page=100"))
        .await?;
    let parents = commit["parents"].as_array();
    let files = commit["files"].as_array();
    if !parents.is_some_and(|parents| parents.len() == 1 && parents[0]["sha"] == base)
        || !files.is_some_and(|files| {
            files.len() == 1
                && files[0]["filename"] == path
                && ["added", "modified"].contains(&files[0]["status"].as_str().unwrap_or(""))
        })
    {
        return Ok(false);
    }
    let file = gateway.get(&format!("/contents/{path}?ref={head}")).await?;
    let tree = sha(&commit["commit"]["tree"], "sha")?;
    let mode = gateway
        .get(&format!("/git/trees/{tree}?recursive=1"))
        .await?;
    let regular = mode["tree"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|file| file["path"] == path && file["mode"] == "100644");
    let value = file["content"].as_str().unwrap_or("").replace('\n', "");
    Ok(regular
        && file["type"] == "file"
        && STANDARD
            .decode(value)
            .is_ok_and(|bytes| bytes == content.as_bytes()))
}

fn valid_pr(gateway: &Gateway, pr: &Value, branch: &str, head: &str) -> bool {
    let repo = format!("{}/{}", gateway.owner, gateway.repo);
    let same_repo = |remote: &Value| {
        remote
            .as_str()
            .is_some_and(|remote| remote.eq_ignore_ascii_case(&repo))
    };
    pr["base"]["ref"] == gateway.base
        && same_repo(&pr["base"]["repo"]["full_name"])
        && pr["head"]["ref"] == branch
        && same_repo(&pr["head"]["repo"]["full_name"])
        && pr["head"]["sha"] == head
}

async fn replace_base(
    pool: &PgPool,
    gateway: &Gateway,
    task: &Value,
    profile: &str,
) -> Result<Value, String> {
    if task["publication_attempt"].as_u64().unwrap_or(0) >= 3 {
        return Ok(blocked(
            "A main avançou repetidamente. Limite de republicações atingido.",
        ));
    }
    let number = task["pr_number"].as_u64().ok_or("PR anterior ausente.")?;
    let branch = task["branch"].as_str().ok_or("Branch anterior ausente.")?;
    let head = sha(task, "head_sha")?;
    let endpoint = format!("/pulls/{number}");
    let pr = gateway.get(&endpoint).await?;
    if !valid_pr(gateway, &pr, branch, head) {
        return Ok(blocked("O PR anterior divergiu do artefato aprovado."));
    }
    if pr["merged"] == true {
        return Ok(if profile == "merge" {
            json!({"state":"pending"})
        } else {
            blocked("O PR foi integrado antes da validação do gateway.")
        });
    }
    if pr["state"] == "open" {
        if !hub::authorize_gateway(pool, task, profile).await {
            return Ok(blocked("Autorização de publicação expirou."));
        }
        let (status, closed) = gateway
            .call(Method::PATCH, &endpoint, Some(json!({"state":"closed"})))
            .await?;
        if !status.is_success() || closed["state"] != "closed" || !closed["merged_at"].is_null() {
            return Err("Não foi possível fechar o PR da base anterior.".into());
        }
    }
    Ok(
        json!({"state":"rebase","details":{"previous_pr":number,"previous_url":pr["html_url"],"previous_head":head}}),
    )
}

async fn merge(
    pool: &PgPool,
    gateway: &Gateway,
    task: &Value,
    branch: &str,
    path: &str,
    content: &str,
) -> Result<Value, String> {
    let Some(number) = task["pr_number"].as_u64() else {
        return Ok(blocked("PR ausente."));
    };
    let head = sha(task, "head_sha")?;
    let base = sha(task, "base_sha")?;
    let pr = gateway.get(&format!("/pulls/{number}")).await?;
    if !valid_pr(gateway, &pr, branch, head) {
        return Ok(blocked("PR divergiu da avaliação."));
    }
    let merged = if pr["merged"] == true {
        gateway.merged_commit(number, &pr).await?
    } else {
        if !gateway.protection().await? || pr["state"] != "open" || pr["draft"] == true {
            return Ok(blocked("Proteções ou mergeabilidade recusaram a operação."));
        }
        if pr["mergeable"].is_null() {
            return Ok(json!({"state":"pending"}));
        }
        let current = gateway.branch().await?;
        if sha(&current["commit"], "sha")? != base {
            if task["kind"] == crate::generated::KIND {
                return replace_base(pool, gateway, task, "merge").await;
            }
            return Ok(blocked("A base do PR avançou."));
        }
        if pr["mergeable"] == false {
            return Ok(blocked("GitHub identificou conflito no PR."));
        }
        if !verify_commit(gateway, base, head, path, content).await? {
            return Ok(blocked("Base avançou ou artefato foi alterado."));
        }
        match gateway.checks(head, "pull_request").await? {
            Check::Pending => return Ok(json!({"state":"pending"})),
            Check::Failed => return Ok(json!({"state":"failed"})),
            Check::Passed => {}
        }
        if !hub::authorize_gateway(pool, task, "merge").await {
            return Ok(blocked("Autorização de merge expirou."));
        }
        let (status, response) = gateway
            .call(
                Method::PUT,
                &format!("/pulls/{number}/merge"),
                Some(json!({"sha":head,"merge_method":"squash"})),
            )
            .await?;
        if matches!(status.as_u16(), 403 | 405 | 409) {
            return Ok(blocked("GitHub não autorizou o merge."));
        }
        if !status.is_success() || response["merged"] != true {
            return Err("Confirmação de merge pendente.".into());
        }
        let confirmed = gateway.get(&format!("/pulls/{number}")).await?;
        if confirmed["merged"] != true {
            return Ok(json!({"state":"pending"}));
        }
        gateway.merged_commit(number, &confirmed).await?
    };
    let current = gateway.branch().await?;
    let latest = sha(&current["commit"], "sha")?;
    if latest != merged {
        let ancestry = gateway
            .get(&format!("/compare/{merged}...{latest}"))
            .await?;
        if !["ahead", "identical"].contains(&ancestry["status"].as_str().unwrap_or("")) {
            return Ok(blocked("O SHA integrado não faz parte da main atual."));
        }
    }
    let state = match gateway.checks(&merged, "push").await? {
        Check::Pending => "pending",
        Check::Failed => "failed",
        Check::Passed => "merged",
    };
    if state == "merged" {
        let file = gateway
            .get(&format!("/contents/{path}?ref={merged}"))
            .await?;
        let bytes = STANDARD.decode(
            file["content"]
                .as_str()
                .unwrap_or_default()
                .replace('\n', ""),
        );
        if file["type"] != "file" || !bytes.is_ok_and(|bytes| bytes == content.as_bytes()) {
            return Ok(blocked(
                "O commit integrado diverge do artefato que o QA aprovou.",
            ));
        }
    }
    Ok(
        json!({"state":state,"merged_sha":merged,"details":{"check":gateway.check,"source":"push","mode":"real","sha":merged}}),
    )
}

fn blocked(reason: &str) -> Value {
    json!({"state":"blocked","details":{"reason":reason,"mode":"real"}})
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{Json, Router, extract::Query, routing::get};
    use std::collections::HashMap;
    #[test]
    fn rejects_alternate_manifest_bytes_or_branch() {
        let content = "{\"schema_version\":1,\"kind\":\"purchase_export\"}\n";
        let digest = format!("{:x}", Sha256::digest(content));
        let id = uuid::Uuid::new_v4().to_string();
        let mut task = json!({"id":id,"revision":1,"branch":format!("agents/compras/{id}-r1"),"kind":"purchase_export","area":"compras",
            "qa_hash":digest,"artifact":{"path":"portal/src/modules/compras/agent-feature.json","content":content,"sha256":digest}});
        assert!(approved(&task).is_some());
        task["artifact"]["path"] = json!(".github/workflows/ci.yml");
        assert!(approved(&task).is_none());
    }

    #[test]
    fn generated_artifact_requires_approved_path_identity_and_digest() {
        let id = uuid::Uuid::new_v4();
        let path = crate::generated::artifact_path("comercial", id);
        let mut task = json!({"id":id,"revision":2,"area":"comercial","kind":"generated_app","mode":"real",
            "review_cycle":1,"publication_attempt":1,"branch":format!("agents/comercial/{id}-r2-c1-p1"),
            "spec":{"allowed_paths":[path]}});
        task["artifact"] = crate::generated::artifact(&task,json!({
            "title":"Contagem","default_days":30,"refresh_seconds":30,
            "widgets":[{"kind":"metric","title":"Notas","dataset":"invoices","category":"","value":"quantity","format":"number"}],
            "datasets":[{"id":"invoices","query":{"table":"invoices","dimensions":[],
                "measures":[{"operation":"count","column":null,"alias":"quantity"}],"filters":[],"order_by":[]}}]
        })).unwrap();
        task["qa_hash"] = task["artifact"]["sha256"].clone();
        assert_eq!(approved(&task).unwrap().1, path);
        let mut altered = task.clone();
        altered["qa_hash"] = json!("replaced");
        assert!(approved(&altered).is_none());
        let mut altered = task.clone();
        altered["branch"] = json!("main");
        assert!(approved(&altered).is_none());
        let mut altered = task.clone();
        altered["artifact"]["path"] = json!(".github/workflows/ci.yml");
        altered["spec"]["allowed_paths"] = json!([".github/workflows/ci.yml"]);
        assert!(approved(&altered).is_none());
        task["mode"] = json!("local");
        assert!(approved(&task).is_none());
    }

    #[tokio::test]
    async fn checks_require_the_expected_head_and_successful_job() {
        const HEAD: &str = "1111111111111111111111111111111111111111";
        const NEXT: &str = "2222222222222222222222222222222222222222";
        let api=Router::new()
            .route("/repos/owner/repo/actions/workflows/ci.yml/runs",get(|Query(query):Query<HashMap<String,String>>|async move {
                let sha=&query["head_sha"];
                Json(json!({"workflow_runs":[{"head_sha":sha,"event":"pull_request","status":"completed",
                    "conclusion":"success","id":8,"run_attempt":1}]}))
            }))
            .route("/repos/owner/repo/actions/runs/8/attempts/1/jobs",get(||async {
                Json(json!({"jobs":[{"name":"verify","head_sha":HEAD,"conclusion":"success"},
                    {"name":"verify","head_sha":NEXT,"conclusion":"neutral"}]}))
            }))
            .route("/repos/owner/repo/issues/3/events",get(||async {
                Json(json!([{"event":"closed","commit_id":NEXT},{"event":"merged","commit_id":HEAD}]))
            }));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            axum::serve(listener, api).await.unwrap();
        });
        let gateway = Gateway {
            client: Client::new(),
            endpoint,
            owner: "owner".into(),
            repo: "repo".into(),
            base: "main".into(),
            token: "test-token".into(),
            check: "verify".into(),
        };
        assert_eq!(
            gateway.checks(HEAD, "pull_request").await.unwrap(),
            Check::Passed
        );
        assert_eq!(
            gateway.checks(NEXT, "pull_request").await.unwrap(),
            Check::Failed
        );
        assert_eq!(gateway.checks(HEAD, "push").await.unwrap(), Check::Pending);
        assert_eq!(
            gateway
                .merged_commit(3, &json!({"merged":true}))
                .await
                .unwrap(),
            HEAD
        );
        server.abort();
    }
}
