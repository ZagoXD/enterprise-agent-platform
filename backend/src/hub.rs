use crate::{generated, mirror};
use axum::{
    Json, Router,
    extract::{Extension, Path, Query},
    http::StatusCode,
    response::{
        IntoResponse, Response,
        sse::{Event, KeepAlive, Sse},
    },
    routing::{get, patch, post},
};
use chrono::NaiveDate;
use futures_util::stream;
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::{PgPool, Postgres, Row, Transaction};
use std::{convert::Infallible, env, time::Duration};
use uuid::Uuid;

#[derive(Clone, Debug)]
pub struct Actor {
    pub id: Uuid,
    pub area: String,
    pub can_write: bool,
    pub is_admin: bool,
}

#[derive(Debug)]
pub struct HubError(pub StatusCode, pub &'static str);

impl IntoResponse for HubError {
    fn into_response(self) -> Response {
        (self.0, Json(json!({"error":self.1}))).into_response()
    }
}

impl From<sqlx::Error> for HubError {
    fn from(error: sqlx::Error) -> Self {
        if matches!(error, sqlx::Error::RowNotFound) {
            return Self(StatusCode::NOT_FOUND, "Solicitação não encontrada");
        }
        let code = error
            .as_database_error()
            .and_then(sqlx::error::DatabaseError::code);
        tracing::warn!(database_code = ?code, "Falha na persistência do Development Hub");
        Self(
            StatusCode::SERVICE_UNAVAILABLE,
            "Development Hub indisponível",
        )
    }
}

const FORBIDDEN: HubError = HubError(StatusCode::FORBIDDEN, "Acesso negado");
const CONFLICT: HubError = HubError(StatusCode::CONFLICT, "A revisão ou etapa mudou");
const INVALID: HubError = HubError(StatusCode::BAD_REQUEST, "Dados da solicitação inválidos");
const REVIEW_ONLY: HubError = HubError(
    StatusCode::CONFLICT,
    "Rascunho disponível somente para revisão",
);
const DESIGN_REVIEW: &str = "design_review";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReviewPlan {
    title: String,
    objective: String,
    scope: Vec<String>,
    acceptance_criteria: Vec<String>,
    dependencies: Vec<String>,
    build_checks: Option<generated::BuildChecks>,
}

impl ReviewPlan {
    pub fn spec(&self, area: &str) -> Result<Value, HubError> {
        if !valid_text(&self.title, 140)
            || !valid_text(&self.objective, 1400)
            || self.scope.is_empty()
            || self.acceptance_criteria.is_empty()
            || self
                .build_checks
                .as_ref()
                .is_some_and(|checks| !checks.is_valid())
            || [&self.scope, &self.acceptance_criteria, &self.dependencies]
                .iter()
                .any(|items| items.len() > 8 || items.iter().any(|item| !valid_text(item, 500)))
        {
            return Err(INVALID);
        }
        Ok(json!({
            "title": self.title.trim(), "area": area, "objective": self.objective.trim(),
            "scope": self.scope, "acceptance_criteria": self.acceptance_criteria,
            "dependencies": self.dependencies, "allowed_paths": [], "priority": "normal",
            "budget_cents": env_money("MAX_TASK_COST_USD", 300),
            "review_only": true, "build_checks": self.build_checks
        }))
    }
}

const SKILL: &str = include_str!("../../skills/development.md");
const EVENT_PROJECTION: &str = "to_jsonb(e) - 'task_id'";

pub fn routes<S>() -> Router<S>
where
    S: Clone + Send + Sync + 'static,
{
    Router::new()
        .route("/api/tasks", get(list_tasks).post(draft))
        .route("/api/tasks/{id}", get(detail).patch(edit))
        .route("/api/tasks/{id}/submit", post(submit))
        .route("/api/tasks/{id}/triage", post(triage))
        .route("/api/tasks/{id}/comments", post(comment))
        .route("/api/tasks/{id}/approve", post(approve))
        .route("/api/tasks/{id}/cancel", post(cancel))
        .route("/api/tasks/{id}/retry", post(retry))
        .route("/api/tasks/{id}/dispatch", post(dispatch))
        .route("/api/tasks/{id}/to-fix", post(to_fix))
        .route("/api/tasks/{id}/events", get(events_feed))
        .route("/api/tasks/{id}/artifact", get(artifact))
        .route("/api/admin/workers", get(admin_workers))
        .route("/api/admin/agent-logs", get(agent_logs))
        .route("/api/admin/orchestration", patch(admin_update))
}

fn valid_text(text: &str, limit: usize) -> bool {
    let size = text.trim().len();
    size > 0 && size <= limit && !text.contains('\0')
}

fn env_limit(name: &str, default: i32, upper: i32) -> i32 {
    env::var(name)
        .ok()
        .and_then(|value| value.parse::<i32>().ok())
        .filter(|value| *value > 0 && *value <= upper)
        .unwrap_or(default)
}

fn digest(text: &str) -> String {
    format!("{:x}", Sha256::digest(text.as_bytes()))
}

fn catalog(
    kind: &str,
) -> Option<(
    &'static str,
    &'static str,
    &'static str,
    &'static [&'static str],
)> {
    match kind {
        "invoice_dashboard" => Some((
            "comercial",
            "COM",
            "portal/src/modules/comercial/agent-feature.tsx",
            &["invoice_summary", "list_branches"],
        )),
        "purchase_export" => Some((
            "compras",
            "CPS",
            "portal/src/modules/compras/agent-feature.json",
            &["list_purchase_orders", "list_branches"],
        )),
        _ => None,
    }
}

fn spec_for(
    kind: &str,
    title: &str,
    description: &str,
    priority: &str,
    budget_cents: i32,
) -> Result<Value, HubError> {
    let (area, _, path, sources) = catalog(kind).ok_or(INVALID)?;
    let (scope, acceptance, out_of_scope) = if kind == "invoice_dashboard" {
        (
            vec![
                "Total de notas e valor emitido",
                "Barras diárias por data de emissão, com filtros de filial e período",
            ],
            vec![
                "Totais conferem com o ERP simulado",
                "Atualiza a cada 30 segundos",
                "Filial fora do escopo é negada",
            ],
            vec![
                "Comparação por status definida na extensão gerada pelo assistente",
                "Escrita no ERP",
                "Alterações em outros setores",
            ],
        )
    } else {
        (
            vec!["Excel de pedidos de compra", "Filtros de filial e data"],
            vec![
                "Aplicar os mesmos filtros da consulta",
                "Planilha abre no Excel",
                "Filial fora do escopo é negada",
            ],
            vec!["Escrita no ERP", "Alterações em outros setores"],
        )
    };
    Ok(json!({
        "title": title.trim(), "area": area, "objective": description.trim(), "scope": scope,
        "out_of_scope": out_of_scope,
        "data_sources": sources, "acceptance_criteria": acceptance, "allowed_paths": [path],
        "risk": "low", "priority": priority, "dependencies": [], "budget_cents": budget_cents,
    }))
}

async fn load_task(tx: &mut Transaction<'_, Postgres>, id: Uuid) -> Result<Value, HubError> {
    Ok(
        sqlx::query_scalar("SELECT to_jsonb(t) FROM tasks t WHERE id=$1 FOR UPDATE")
            .bind(id)
            .fetch_one(&mut **tx)
            .await?,
    )
}

fn uuid(value: &Value, field: &str) -> Result<Uuid, HubError> {
    value[field]
        .as_str()
        .and_then(|id| id.parse().ok())
        .ok_or(INVALID)
}

fn rev(task: &Value) -> i32 {
    task["revision"].as_i64().unwrap_or_default() as i32
}

fn status(task: &Value) -> &str {
    task["status"].as_str().unwrap_or("")
}

fn readable(actor: &Actor, task: &Value) -> Result<(), HubError> {
    if actor.is_admin || (actor.can_write && task["area"] == actor.area) {
        return Ok(());
    }
    Err(FORBIDDEN)
}

fn writable(actor: &Actor, task: &Value) -> Result<(), HubError> {
    if actor.is_admin
        || (actor.can_write
            && uuid(task, "requester_id")? == actor.id
            && task["area"] == actor.area)
    {
        return Ok(());
    }
    Err(FORBIDDEN)
}

fn visible(mut task: Value, actor: &Actor) -> Value {
    if let Some(fields) = task.as_object_mut() {
        let can_submit = fields["kind"] != DESIGN_REVIEW
            && matches!(fields["status"].as_str(), Some("DRAFT" | "BACKLOG"))
            && (actor.is_admin || fields["requester_id"] == actor.id.to_string());
        if !can_submit {
            fields.remove("nonce");
        }
        fields.remove("artifact");
        fields.remove("published_artifact");
        fields.remove("qa_hash");
    }
    task
}

async fn event(
    tx: &mut Transaction<'_, Postgres>,
    id: Uuid,
    actor_id: Option<Uuid>,
    from: Option<&str>,
    to: &str,
    reason: &str,
    details: Value,
) -> Result<(), HubError> {
    sqlx::query("INSERT INTO task_events(task_id,revision,actor_id,from_status,status,reason,details) SELECT id,revision,$2,$3,$4,$5,$6 FROM tasks WHERE id=$1")
        .bind(id).bind(actor_id).bind(from).bind(to).bind(reason).bind(details)
        .execute(&mut **tx).await?;
    Ok(())
}

async fn transition(
    tx: &mut Transaction<'_, Postgres>,
    id: Uuid,
    actor_id: Option<Uuid>,
    from: &str,
    to: &str,
    reason: &str,
    details: Value,
) -> Result<(), HubError> {
    let changed = sqlx::query("UPDATE tasks SET status=$3,updated_at=now(),blocked_reason=CASE WHEN $3 IN ('BLOCKED','FAILED') THEN $4 ELSE NULL END WHERE id=$1 AND status=$2")
        .bind(id).bind(from).bind(to).bind(reason).execute(&mut **tx).await?.rows_affected();
    if changed != 1 {
        return Err(CONFLICT);
    }
    if to == "DONE" {
        sqlx::query(
            "UPDATE tasks SET published_artifact=artifact WHERE id=$1 AND kind='generated_app'",
        )
        .bind(id)
        .execute(&mut **tx)
        .await?;
    }
    if matches!(to, "DONE" | "FAILED" | "BLOCKED" | "CANCELLED" | "BACKLOG") {
        sqlx::query("DELETE FROM area_locks WHERE owner_task_id=$1")
            .bind(id)
            .execute(&mut **tx)
            .await?;
    }
    event(tx, id, actor_id, Some(from), to, reason, details).await
}

async fn save_revision(
    tx: &mut Transaction<'_, Postgres>,
    id: Uuid,
    revision: i32,
    actor_id: Uuid,
    spec: &Value,
) -> Result<(), HubError> {
    sqlx::query("INSERT INTO task_revisions(task_id,revision,authored_by,spec,spec_sha256) VALUES($1,$2,$3,$4,$5)")
        .bind(id).bind(revision).bind(actor_id).bind(spec).bind(digest(&spec.to_string()))
        .execute(&mut **tx).await?;
    Ok(())
}

async fn enqueue(
    tx: &mut Transaction<'_, Postgres>,
    id: Uuid,
    revision: i32,
    kind: &str,
) -> Result<(), HubError> {
    sqlx::query("INSERT INTO jobs(task_id,revision,kind) VALUES($1,$2,$3) ON CONFLICT(task_id,revision,kind) DO UPDATE SET state='queued', fence=jobs.fence+1, attempts=0, available_at=now(), worker_id=NULL, lease_until=NULL")
        .bind(id).bind(revision).bind(kind).execute(&mut **tx).await?;
    Ok(())
}

pub async fn create_draft(
    pool: &PgPool,
    actor: &Actor,
    title: &str,
    description: &str,
    kind: &str,
) -> Result<Value, HubError> {
    let (area, prefix, _, _) = catalog(kind).ok_or(INVALID)?;
    if !actor.is_admin && (!actor.can_write || actor.area != area) {
        return Err(FORBIDDEN);
    }
    if !valid_text(title, 140) || !valid_text(description, 4000) {
        return Err(INVALID);
    }
    let spec = spec_for(
        kind,
        title,
        description,
        "normal",
        env_money("MAX_TASK_COST_USD", 300),
    )?;
    let mut tx = pool.begin().await?;
    let response = insert_draft(&mut tx, actor, kind, prefix, &spec).await?;
    tx.commit().await?;
    Ok(response)
}

pub async fn create_review_draft(
    tx: &mut Transaction<'_, Postgres>,
    actor: &Actor,
    spec: &Value,
) -> Result<Value, HubError> {
    if !(actor.can_write || actor.is_admin) || spec["area"] != actor.area {
        return Err(FORBIDDEN);
    }
    insert_draft(tx, actor, DESIGN_REVIEW, "REV", spec).await
}

async fn insert_draft(
    tx: &mut Transaction<'_, Postgres>,
    actor: &Actor,
    kind: &str,
    prefix: &str,
    spec: &Value,
) -> Result<Value, HubError> {
    let id = Uuid::new_v4();
    let mode = if is_real("GITHUB_MODE") {
        "real"
    } else {
        "mock"
    };
    sqlx::query("INSERT INTO tasks(id,code,area,requester_id,title,description,kind,status,nonce,spec,budget_cents,mode) VALUES($1,$2 || '-' || nextval('task_code_seq')::text,$3,$4,$5,$6,$7,'DRAFT',$8,$9,$10,$11)")
        .bind(id).bind(prefix).bind(spec["area"].as_str()).bind(actor.id)
        .bind(spec["title"].as_str()).bind(spec["objective"].as_str()).bind(kind)
        .bind(Uuid::new_v4()).bind(spec).bind(spec["budget_cents"].as_i64().ok_or(INVALID)? as i32)
        .bind(mode).execute(&mut **tx).await?;
    save_revision(tx, id, 1, actor.id, spec).await?;
    event(
        tx,
        id,
        Some(actor.id),
        None,
        "DRAFT",
        "Proposta criada",
        json!({}),
    )
    .await?;
    Ok(visible(load_task(tx, id).await?, actor))
}

pub async fn submit_draft(
    pool: &PgPool,
    actor: &Actor,
    id: Uuid,
    revision: i32,
    nonce: Uuid,
) -> Result<Value, HubError> {
    let mut tx = pool.begin().await?;
    let task = load_task(&mut tx, id).await?;
    writable(actor, &task)?;
    if task["kind"] == DESIGN_REVIEW {
        return Err(REVIEW_ONLY);
    }
    if task["kind"] == generated::KIND && !is_real("LLM_MODE") {
        return Err(HubError(
            StatusCode::CONFLICT,
            "Ative o modo OpenAI real para executar a proposta",
        ));
    }
    if rev(&task) != revision || uuid(&task, "nonce")? != nonce {
        return Err(CONFLICT);
    }
    let current = status(&task);
    if matches!(current, "DRAFT" | "BACKLOG") {
        sqlx::query("UPDATE task_revisions SET approved_at=now() WHERE task_id=$1 AND revision=$2 AND approved_at IS NULL")
            .bind(id).bind(revision).execute(&mut *tx).await?;
        transition(
            &mut tx,
            id,
            Some(actor.id),
            current,
            "READY",
            "Revisão aprovada pelo solicitante",
            json!({}),
        )
        .await?;
        enqueue(&mut tx, id, revision, "dev").await?;
    }
    let response = visible(load_task(&mut tx, id).await?, actor);
    tx.commit().await?;
    Ok(response)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DraftInput {
    title: String,
    description: String,
    kind: String,
    area: Option<String>,
}

async fn draft(
    Extension(pool): Extension<PgPool>,
    Extension(actor): Extension<Actor>,
    Json(input): Json<DraftInput>,
) -> Result<Json<Value>, HubError> {
    if let Some(area) = input.area.as_deref()
        && catalog(&input.kind).is_none_or(|item| item.0 != area)
    {
        return Err(FORBIDDEN);
    }
    Ok(Json(
        create_draft(&pool, &actor, &input.title, &input.description, &input.kind).await?,
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SubmitInput {
    revision: i32,
    nonce: Uuid,
}

async fn submit(
    Extension(pool): Extension<PgPool>,
    Extension(actor): Extension<Actor>,
    Path(id): Path<Uuid>,
    Json(input): Json<SubmitInput>,
) -> Result<Json<Value>, HubError> {
    Ok(Json(
        submit_draft(&pool, &actor, id, input.revision, input.nonce).await?,
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TriageInput {
    revision: i32,
}

async fn triage(
    Extension(pool): Extension<PgPool>,
    Extension(actor): Extension<Actor>,
    Path(id): Path<Uuid>,
    Json(input): Json<TriageInput>,
) -> Result<Json<Value>, HubError> {
    Ok(Json(
        submit_review(&pool, &actor, id, input.revision).await?,
    ))
}

pub async fn submit_review(
    pool: &PgPool,
    actor: &Actor,
    id: Uuid,
    revision: i32,
) -> Result<Value, HubError> {
    let mut tx = pool.begin().await?;
    let task = load_task(&mut tx, id).await?;
    writable(actor, &task)?;
    let current = status(&task);
    if task["kind"] != DESIGN_REVIEW
        || rev(&task) != revision
        || !matches!(current, "DRAFT" | "BACKLOG")
    {
        return Err(CONFLICT);
    }
    if task["triage_submitted_at"].is_null() {
        sqlx::query("UPDATE tasks SET triage_submitted_at=now() WHERE id=$1")
            .bind(id)
            .execute(&mut *tx)
            .await?;
        transition(
            &mut tx,
            id,
            Some(actor.id),
            current,
            "BACKLOG",
            "Proposta publicada para triagem da TI",
            json!({}),
        )
        .await?;
    }
    let response = visible(load_task(&mut tx, id).await?, actor);
    tx.commit().await?;
    Ok(response)
}

pub async fn execute_review(
    pool: &PgPool,
    actor: &Actor,
    id: Uuid,
    revision: i32,
) -> Result<Value, HubError> {
    if !is_real("LLM_MODE") {
        return Err(HubError(
            StatusCode::CONFLICT,
            "Ative o modo OpenAI real para executar a proposta",
        ));
    }
    let mut tx = pool.begin().await?;
    let task = load_task(&mut tx, id).await?;
    writable(actor, &task)?;
    let current = status(&task);
    if task["kind"] == generated::KIND
        && revision.checked_add(1) == Some(rev(&task))
        && !matches!(current, "BACKLOG" | "DRAFT" | "CANCELLED")
    {
        return Ok(visible(task, actor));
    }
    if task["kind"] != DESIGN_REVIEW
        || rev(&task) != revision
        || !matches!(current, "DRAFT" | "BACKLOG")
    {
        return Err(CONFLICT);
    }
    let next_revision = revision.checked_add(1).ok_or(CONFLICT)?;
    let area = task["area"].as_str().ok_or(INVALID)?;
    let mut spec = task["spec"].clone();
    spec["review_only"] = json!(false);
    spec["allowed_paths"] = json!([generated::artifact_path(area, id)]);
    let mode = if is_real("GITHUB_MODE") {
        "real"
    } else {
        "local"
    };
    sqlx::query("UPDATE tasks SET kind=$2,mode=$6,revision=$3,spec=$4,nonce=$5,triage_submitted_at=NULL WHERE id=$1")
        .bind(id).bind(generated::KIND).bind(next_revision).bind(&spec).bind(Uuid::new_v4()).bind(mode)
        .execute(&mut *tx).await?;
    save_revision(&mut tx, id, next_revision, actor.id, &spec).await?;
    sqlx::query("UPDATE task_revisions SET approved_at=now() WHERE task_id=$1 AND revision=$2")
        .bind(id)
        .bind(next_revision)
        .execute(&mut *tx)
        .await?;
    transition(
        &mut tx,
        id,
        Some(actor.id),
        current,
        "SPEC_QUEUED",
        "Rascunho aprovado e encaminhado à especificação técnica",
        json!({}),
    )
    .await?;
    enqueue(&mut tx, id, next_revision, "spec").await?;
    let task = visible(load_task(&mut tx, id).await?, actor);
    tx.commit().await?;
    Ok(task)
}

#[derive(Deserialize)]
struct Filters {
    area: Option<String>,
    status: Option<String>,
    priority: Option<String>,
    requester_id: Option<Uuid>,
    created_from: Option<NaiveDate>,
    created_to: Option<NaiveDate>,
    max_cost: Option<i32>,
}

async fn list_tasks(
    Extension(pool): Extension<PgPool>,
    Extension(actor): Extension<Actor>,
    Query(filters): Query<Filters>,
) -> Result<Json<Value>, HubError> {
    if !actor.is_admin
        && (!actor.can_write
            || filters
                .area
                .as_ref()
                .is_some_and(|area| area != &actor.area))
    {
        return Err(FORBIDDEN);
    }
    let tasks = sqlx::query_scalar::<_, Value>(
        "SELECT (to_jsonb(t) - 'artifact' - 'qa_hash') ||
         jsonb_build_object('activity',(SELECT activity FROM task_worker_activity WHERE task_id=t.id)) FROM tasks t
         WHERE ($1 OR area=$2) AND ($3::text IS NULL OR area=$3)
           AND ($4::text IS NULL OR status=$4) AND ($5::text IS NULL OR priority=$5)
           AND ($6::uuid IS NULL OR requester_id=$6)
           AND ($7::date IS NULL OR (created_at AT TIME ZONE 'America/Sao_Paulo')::date >= $7)
           AND ($8::date IS NULL OR (created_at AT TIME ZONE 'America/Sao_Paulo')::date <= $8)
           AND ($9::integer IS NULL OR spent_cents <= $9)
         ORDER BY updated_at DESC LIMIT 200",
    )
    .bind(actor.is_admin)
    .bind(&actor.area)
    .bind(&filters.area)
    .bind(&filters.status)
    .bind(&filters.priority)
    .bind(filters.requester_id)
    .bind(filters.created_from)
    .bind(filters.created_to)
    .bind(filters.max_cost)
    .fetch_all(&pool)
    .await?;
    Ok(Json(
        json!({"tasks":tasks.into_iter().map(|task| visible(task, &actor)).collect::<Vec<_>>()}),
    ))
}

async fn request_task(pool: &PgPool, actor: &Actor, id: Uuid) -> Result<Value, HubError> {
    let task = sqlx::query_scalar::<_, Value>(
        "SELECT (to_jsonb(t) - 'artifact' - 'qa_hash') ||
         jsonb_build_object('activity',(SELECT activity FROM task_worker_activity WHERE task_id=t.id))
         FROM tasks t WHERE id=$1",
    )
    .bind(id)
    .fetch_one(pool)
    .await?;
    readable(actor, &task)?;
    Ok(visible(task, actor))
}

pub async fn chat_task_status(
    pool: &PgPool,
    actor: &Actor,
    code: &str,
) -> Result<(Value, String), HubError> {
    let id = sqlx::query_scalar::<_, Uuid>("SELECT id FROM tasks WHERE code=$1")
        .bind(code.to_ascii_uppercase())
        .fetch_one(pool)
        .await?;
    let task = request_task(pool, actor, id).await?;
    let event = sqlx::query_scalar::<_, Value>(
        "SELECT jsonb_build_object('reason',reason,'review',details#>>'{review,summary}')
         FROM task_events WHERE task_id=$1 AND status=$2 ORDER BY id DESC LIMIT 1",
    )
    .bind(id)
    .bind(status(&task))
    .fetch_optional(pool)
    .await?
    .unwrap_or_default();
    let stage = if task["dispatch_held"] == true {
        "Suspensa pela administração"
    } else {
        match status(&task) {
            "DRAFT" => "Rascunho",
            "BACKLOG" => "Backlog · aguardando triagem da TI",
            "SPEC_QUEUED" => "Na fila de especificação",
            "SPECIFYING" => "Em especificação técnica",
            "READY" => "Pronta para o Dev",
            "PLANNING" => "Em planejamento",
            "DEVELOPING" => "Em desenvolvimento",
            "QA_QUEUED" => "Na fila de QA",
            "QA_REVIEW" => "Em validação de QA",
            "CHANGES_REQUESTED" => "To fix",
            "PR_OPEN" => "Em preparação para publicação",
            "CI_RUNNING" => "Aguardando os checks do PR",
            "MERGE_READY" => "Pronta para integrar",
            "MERGING" if task["merged_sha"].is_string() => {
                "Integrada no GitHub · aguardando validação da main"
            }
            "MERGING" => "Integrando",
            "DONE" => "Concluída",
            "BLOCKED" => "Bloqueada",
            "FAILED" => "Falhou",
            "CANCELLED" => "Cancelada",
            _ => "Etapa indisponível",
        }
    };
    let mut answer = format!("{} · {stage}.", task["code"].as_str().ok_or(INVALID)?);
    if let Some(reason) = event["reason"].as_str() {
        answer.push_str("\n\nÚltimo registro no Development Hub — ");
        answer.push_str(reason);
        answer.push('.');
        if let Some(review) = event["review"].as_str().filter(|value| !value.is_empty()) {
            answer.push_str("\n\nParecer registrado — ");
            answer.push_str(review);
        }
    }
    Ok((
        json!({"id":task["id"],"code":task["code"],"title":task["title"],"status":task["status"],"kind":task["kind"]}),
        answer,
    ))
}

async fn fetch_events(pool: &PgPool, id: Uuid, after: i64) -> Result<Vec<Value>, sqlx::Error> {
    sqlx::query_scalar(&format!(
        "SELECT {EVENT_PROJECTION} FROM task_events e WHERE task_id=$1 AND id>$2 ORDER BY id LIMIT 250"
    )).bind(id).bind(after).fetch_all(pool).await
}

async fn detail(
    Extension(pool): Extension<PgPool>,
    Extension(actor): Extension<Actor>,
    Path(id): Path<Uuid>,
) -> Result<Json<Value>, HubError> {
    let task = request_task(&pool, &actor, id).await?;
    let events = fetch_events(&pool, id, 0).await?;
    let comments = sqlx::query_scalar::<_, Value>(
        "SELECT to_jsonb(c) - 'task_id' FROM task_comments c WHERE task_id=$1 ORDER BY id LIMIT 200",
    ).bind(id).fetch_all(&pool).await?;
    let revisions = sqlx::query_scalar::<_, Value>(
        "SELECT to_jsonb(r) - 'task_id' FROM task_revisions r WHERE task_id=$1 ORDER BY revision DESC LIMIT 20",
    ).bind(id).fetch_all(&pool).await?;
    Ok(Json(
        json!({"task":task,"events":events,"comments":comments,"revisions":revisions}),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EditInput {
    revision: i32,
    title: String,
    description: String,
    priority: Option<String>,
}

async fn edit(
    Extension(pool): Extension<PgPool>,
    Extension(actor): Extension<Actor>,
    Path(id): Path<Uuid>,
    Json(input): Json<EditInput>,
) -> Result<Json<Value>, HubError> {
    if !valid_text(&input.title, 140) || !valid_text(&input.description, 4000) {
        return Err(INVALID);
    }
    let mut tx = pool.begin().await?;
    let task = load_task(&mut tx, id).await?;
    writable(&actor, &task)?;
    let previous = status(&task);
    if rev(&task) != input.revision
        || !matches!(
            previous,
            "DRAFT" | "BACKLOG" | "READY" | "BLOCKED" | "FAILED"
        )
        || task["pr_number"].is_number()
    {
        return Err(CONFLICT);
    }
    let priority = input
        .priority
        .as_deref()
        .or(task["priority"].as_str())
        .unwrap_or("normal");
    if !matches!(priority, "high" | "normal" | "low") {
        return Err(INVALID);
    }
    let revision = input.revision + 1;
    let review = task["kind"] == DESIGN_REVIEW;
    let spec = if review || task["kind"] == generated::KIND {
        let mut spec = task["spec"].clone();
        spec["title"] = json!(input.title.trim());
        spec["objective"] = json!(input.description.trim());
        spec["priority"] = json!(priority);
        spec
    } else {
        spec_for(
            task["kind"].as_str().ok_or(INVALID)?,
            &input.title,
            &input.description,
            priority,
            task["budget_cents"].as_i64().unwrap_or(300) as i32,
        )?
    };
    sqlx::query("UPDATE tasks SET title=$2, description=$3, priority=$4, spec=$5, revision=$6, nonce=$7, review_cycle=0, artifact=NULL, qa_hash=NULL, branch=NULL, base_sha=NULL, head_sha=NULL, triage_submitted_at=NULL WHERE id=$1")
        .bind(id).bind(input.title.trim()).bind(input.description.trim()).bind(priority).bind(&spec).bind(revision).bind(Uuid::new_v4())
        .execute(&mut *tx).await?;
    save_revision(&mut tx, id, revision, actor.id, &spec).await?;
    invalidate_jobs(&mut tx, id).await?;
    transition(
        &mut tx,
        id,
        Some(actor.id),
        previous,
        if review { "DRAFT" } else { "BACKLOG" },
        "Nova revisão exige confirmação",
        json!({}),
    )
    .await?;
    let task = visible(load_task(&mut tx, id).await?, &actor);
    tx.commit().await?;
    Ok(Json(task))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CommentInput {
    body: String,
}

async fn comment(
    Extension(pool): Extension<PgPool>,
    Extension(actor): Extension<Actor>,
    Path(id): Path<Uuid>,
    Json(input): Json<CommentInput>,
) -> Result<Json<Value>, HubError> {
    if !valid_text(&input.body, 3000) {
        return Err(INVALID);
    }
    request_task(&pool, &actor, id).await?;
    let comment = sqlx::query_scalar(
        "INSERT INTO task_comments(task_id,actor_id,body) VALUES($1,$2,$3) RETURNING to_jsonb(task_comments) - 'task_id'",
    ).bind(id).bind(actor.id).bind(input.body.trim()).fetch_one(&pool).await?;
    Ok(Json(comment))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReasonInput {
    reason: String,
}

async fn invalidate_jobs(tx: &mut Transaction<'_, Postgres>, id: Uuid) -> Result<(), HubError> {
    sqlx::query("UPDATE jobs SET state='cancelled', fence=fence+1, worker_id=NULL, lease_until=NULL WHERE task_id=$1 AND state!='complete'")
        .bind(id).execute(&mut **tx).await?;
    sqlx::query("UPDATE runs SET completed_at=now(),result=jsonb_build_object('state','cancelled') WHERE task_id=$1 AND completed_at IS NULL")
        .bind(id).execute(&mut **tx).await?;
    Ok(())
}

async fn cancel(
    Extension(pool): Extension<PgPool>,
    Extension(actor): Extension<Actor>,
    Path(id): Path<Uuid>,
    Json(input): Json<ReasonInput>,
) -> Result<Json<Value>, HubError> {
    if !valid_text(&input.reason, 500) {
        return Err(INVALID);
    }
    let mut tx = pool.begin().await?;
    let task = load_task(&mut tx, id).await?;
    writable(&actor, &task)?;
    let current = status(&task);
    if current == "CANCELLED" {
        return Ok(Json(visible(task, &actor)));
    }
    if matches!(current, "DONE" | "MERGING")
        || (task["mode"] == "real" && matches!(current, "PR_OPEN" | "CI_RUNNING" | "MERGE_READY"))
    {
        return Err(CONFLICT);
    }
    invalidate_jobs(&mut tx, id).await?;
    transition(
        &mut tx,
        id,
        Some(actor.id),
        current,
        "CANCELLED",
        "Tarefa cancelada",
        json!({"reason":input.reason}),
    )
    .await?;
    let task = visible(load_task(&mut tx, id).await?, &actor);
    tx.commit().await?;
    Ok(Json(task))
}

async fn retry(
    Extension(pool): Extension<PgPool>,
    Extension(actor): Extension<Actor>,
    Path(id): Path<Uuid>,
    Json(input): Json<ReasonInput>,
) -> Result<Json<Value>, HubError> {
    if !actor.is_admin {
        return Err(FORBIDDEN);
    }
    if !valid_text(&input.reason, 500) {
        return Err(INVALID);
    }
    let mut tx = pool.begin().await?;
    let task = load_task(&mut tx, id).await?;
    let current = status(&task);
    if !(matches!(current, "BLOCKED" | "FAILED" | "CHANGES_REQUESTED")
        || current == "BACKLOG" && task["kind"] == generated::KIND)
        || task["pr_number"].is_number()
        || task["merged_sha"].is_string()
    {
        return Err(CONFLICT);
    }
    let approved: bool = sqlx::query_scalar(
        "SELECT approved_at IS NOT NULL FROM task_revisions WHERE task_id=$1 AND revision=$2",
    )
    .bind(id)
    .bind(rev(&task))
    .fetch_one(&mut *tx)
    .await?;
    if !approved {
        return Err(CONFLICT);
    }
    invalidate_jobs(&mut tx, id).await?;
    sqlx::query("UPDATE tasks SET artifact=NULL, qa_hash=NULL, dispatch_held=false, dispatch_worker=NULL, dispatch_requested_at=NULL,
        publication_attempt=publication_attempt+CASE WHEN kind='generated_app' AND mode='real' THEN 1 ELSE 0 END WHERE id=$1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    let needs_spec = task["kind"] == generated::KIND && task["technical_plan"].is_null();
    let next = if needs_spec { "SPEC_QUEUED" } else { "READY" };
    transition(
        &mut tx,
        id,
        Some(actor.id),
        current,
        next,
        "Reprocessamento autorizado",
        json!({"reason":input.reason}),
    )
    .await?;
    enqueue(
        &mut tx,
        id,
        rev(&task),
        if needs_spec { "spec" } else { "dev" },
    )
    .await?;
    let task = visible(load_task(&mut tx, id).await?, &actor);
    tx.commit().await?;
    Ok(Json(task))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DispatchInput {
    action: DispatchAction,
    worker_id: Option<String>,
    reason: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum DispatchAction {
    Assign,
    Remove,
}

async fn dispatch(
    Extension(pool): Extension<PgPool>,
    Extension(actor): Extension<Actor>,
    Path(id): Path<Uuid>,
    Json(input): Json<DispatchInput>,
) -> Result<Json<Value>, HubError> {
    if !actor.is_admin {
        return Err(FORBIDDEN);
    }
    if !valid_text(&input.reason, 500) {
        return Err(INVALID);
    }
    let mut tx = pool.begin().await?;
    let task = load_task(&mut tx, id).await?;
    let current = status(&task);
    let assigning = matches!(input.action, DispatchAction::Assign);
    let publishing = matches!(current, "PR_OPEN" | "CI_RUNNING" | "MERGE_READY");
    let specifying = matches!(current, "SPEC_QUEUED" | "SPECIFYING")
        || current == "CHANGES_REQUESTED" && task["technical_plan"].is_null();
    if !(publishing
        || specifying
        || matches!(current, "READY" | "CHANGES_REQUESTED")
        || !assigning
            && matches!(
                current,
                "PLANNING" | "DEVELOPING" | "QA_QUEUED" | "QA_REVIEW"
            ))
        || (!publishing && task["pr_number"].is_number())
    {
        return Err(CONFLICT);
    }
    if let Some(worker) = &input.worker_id {
        let online: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM worker_slots WHERE id=$1 AND kind='dev' AND last_seen>now()-interval '1 minute')",
        ).bind(worker).fetch_one(&mut *tx).await?;
        if !assigning || publishing || specifying || !online {
            return Err(INVALID);
        }
    }
    invalidate_jobs(&mut tx, id).await?;
    if !publishing {
        sqlx::query("DELETE FROM area_locks WHERE owner_task_id=$1")
            .bind(id)
            .execute(&mut *tx)
            .await?;
        sqlx::query("UPDATE tasks SET artifact=NULL,qa_hash=NULL WHERE id=$1")
            .bind(id)
            .execute(&mut *tx)
            .await?;
    }
    sqlx::query("UPDATE tasks SET dispatch_held=$2,dispatch_worker=$3,dispatch_requested_at=CASE WHEN $2 THEN NULL ELSE now() END WHERE id=$1")
        .bind(id).bind(!assigning).bind(&input.worker_id).execute(&mut *tx).await?;
    let next = if specifying && current != "CHANGES_REQUESTED" {
        "SPEC_QUEUED"
    } else if publishing || current == "CHANGES_REQUESTED" {
        current
    } else {
        "READY"
    };
    let reason = if assigning {
        "Tarefa atribuída aos bots por TI ou Diretoria"
    } else {
        "Tarefa retirada dos bots por TI ou Diretoria"
    };
    transition(
        &mut tx,
        id,
        Some(actor.id),
        current,
        next,
        reason,
        json!({"reason":input.reason.trim(),"worker":input.worker_id}),
    )
    .await?;
    if assigning {
        let profile = match current {
            _ if specifying => "spec",
            "PR_OPEN" | "CI_RUNNING" => "ci",
            "MERGE_READY" => "merge",
            _ => "dev",
        };
        enqueue(&mut tx, id, rev(&task), profile).await?;
    }
    let task = visible(load_task(&mut tx, id).await?, &actor);
    tx.commit().await?;
    Ok(Json(task))
}

async fn to_fix(
    Extension(pool): Extension<PgPool>,
    Extension(actor): Extension<Actor>,
    Path(id): Path<Uuid>,
    Json(input): Json<ReasonInput>,
) -> Result<Json<Value>, HubError> {
    Ok(Json(
        request_fix(&pool, &actor, &id.to_string(), &input.reason).await?,
    ))
}

pub async fn request_fix(
    pool: &PgPool,
    actor: &Actor,
    reference: &str,
    reason: &str,
) -> Result<Value, HubError> {
    if !valid_text(reason, 500) {
        return Err(INVALID);
    }
    let mut tx = pool.begin().await?;
    let id: Uuid = sqlx::query_scalar("SELECT id FROM tasks WHERE code=$1 OR id=$2")
        .bind(reference.to_ascii_uppercase())
        .bind(Uuid::parse_str(reference).ok())
        .fetch_one(&mut *tx)
        .await?;
    let task = load_task(&mut tx, id).await?;
    readable(actor, &task)?;
    let current = status(&task);
    if task["kind"] != generated::KIND
        || !matches!(
            current,
            "DONE"
                | "BLOCKED"
                | "FAILED"
                | "READY"
                | "PLANNING"
                | "DEVELOPING"
                | "QA_QUEUED"
                | "QA_REVIEW"
                | "CHANGES_REQUESTED"
        )
        || (task["pr_number"].is_number() && current != "DONE")
    {
        return Err(CONFLICT);
    }
    let approved: bool = sqlx::query_scalar(
        "SELECT approved_at IS NOT NULL FROM task_revisions WHERE task_id=$1 AND revision=$2",
    )
    .bind(id)
    .bind(rev(&task))
    .fetch_one(&mut *tx)
    .await?;
    if !approved {
        return Err(CONFLICT);
    }
    invalidate_jobs(&mut tx, id).await?;
    sqlx::query("INSERT INTO task_comments(task_id,actor_id,body) VALUES($1,$2,$3)")
        .bind(id)
        .bind(actor.id)
        .bind(reason.trim())
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE tasks SET review_cycle=review_cycle+1,publication_attempt=0,
        dispatch_worker=NULL,dispatch_requested_at=NULL,artifact=NULL,qa_hash=NULL,base_sha=NULL,head_sha=NULL,
        pr_number=NULL,pr_url=NULL,merged_sha=NULL WHERE id=$1").bind(id).execute(&mut *tx).await?;
    transition(
        &mut tx,
        id,
        Some(actor.id),
        current,
        "CHANGES_REQUESTED",
        "Correção solicitada",
        json!({"comment":reason.trim(),"previous_pr":task["pr_number"]}),
    )
    .await?;
    if task["dispatch_held"] != true {
        let profile = if task["technical_plan"].is_null() {
            "spec"
        } else {
            "dev"
        };
        enqueue(&mut tx, id, rev(&task), profile).await?;
    }
    let result = visible(load_task(&mut tx, id).await?, actor);
    tx.commit().await?;
    Ok(result)
}

async fn approve(
    Extension(pool): Extension<PgPool>,
    Extension(actor): Extension<Actor>,
    Path(id): Path<Uuid>,
    Json(input): Json<ReasonInput>,
) -> Result<Json<Value>, HubError> {
    if !actor.is_admin {
        return Err(FORBIDDEN);
    }
    if !valid_text(&input.reason, 500) {
        return Err(INVALID);
    }
    let mut tx = pool.begin().await?;
    let task = load_task(&mut tx, id).await?;
    if status(&task) != "MERGE_READY" {
        return Err(CONFLICT);
    }
    let hash = task["qa_hash"].as_str().ok_or(CONFLICT)?;
    let head = task["head_sha"].as_str().ok_or(CONFLICT)?;
    let inserted = sqlx::query("INSERT INTO task_approvals(task_id,revision,qa_hash,head_sha,actor_id,reason) VALUES($1,$2,$3,$4,$5,$6) ON CONFLICT DO NOTHING")
        .bind(id).bind(rev(&task)).bind(hash).bind(head).bind(actor.id).bind(input.reason.trim())
        .execute(&mut *tx).await?.rows_affected();
    if inserted == 1 {
        event(
            &mut tx,
            id,
            Some(actor.id),
            Some("MERGE_READY"),
            "MERGE_READY",
            "Publicação autorizada por TI",
            json!({"reason":input.reason}),
        )
        .await?;
    }
    tx.commit().await?;
    Ok(Json(json!({"approved":true})))
}

#[derive(Deserialize)]
struct EventCursor {
    after: Option<i64>,
}

async fn events_feed(
    Extension(pool): Extension<PgPool>,
    Extension(actor): Extension<Actor>,
    Extension(session): Extension<crate::auth::Session>,
    Path(id): Path<Uuid>,
    Query(cursor): Query<EventCursor>,
    headers: axum::http::HeaderMap,
) -> Result<impl IntoResponse, HubError> {
    request_task(&pool, &actor, id).await?;
    let last = headers
        .get("last-event-id")
        .and_then(|header| header.to_str().ok())
        .and_then(|value| value.parse::<i64>().ok())
        .or(cursor.after)
        .unwrap_or(0)
        .max(0);
    let state = (
        pool,
        actor,
        session.hash,
        id,
        last,
        Vec::<Value>::new(),
        tokio::time::Instant::now(),
    );
    let updates = stream::unfold(
        state,
        |(pool, actor, session_hash, id, mut last, mut pending, started)| async move {
            loop {
                if started.elapsed() > Duration::from_secs(45) {
                    return None;
                }
                if let Some(data) = pending.pop() {
                    last = data["id"].as_i64().unwrap_or(last);
                    let event = Event::default()
                        .event("task")
                        .id(last.to_string())
                        .data(data.to_string());
                    return Some((
                        Ok::<Event, Infallible>(event),
                        (pool, actor, session_hash, id, last, pending, started),
                    ));
                }
                let still_allowed = sqlx::query_scalar::<_, bool>(
                "SELECT EXISTS(SELECT 1 FROM users u JOIN tasks t ON t.id=$2 JOIN sessions s ON s.user_id=u.id AND s.token_hash=$3 AND s.expires_at>now() WHERE u.id=$1 AND u.active AND (u.role='admin' OR (u.role='keyuser' AND u.area=t.area)))",
            ).bind(actor.id).bind(id).bind(&session_hash).fetch_one(&pool).await.ok()?;
                if !still_allowed {
                    return None;
                }
                pending = fetch_events(&pool, id, last).await.ok()?;
                pending.reverse();
                if pending.is_empty() {
                    tokio::time::sleep(Duration::from_secs(1)).await;
                }
            }
        },
    );
    Ok(Sse::new(updates).keep_alive(KeepAlive::new().interval(Duration::from_secs(10))))
}

async fn admin_workers(
    Extension(pool): Extension<PgPool>,
    Extension(actor): Extension<Actor>,
) -> Result<Json<Value>, HubError> {
    if !actor.is_admin {
        return Err(FORBIDDEN);
    }
    let workers = sqlx::query_scalar::<_, Value>(
        "SELECT to_jsonb(s) || jsonb_build_object('online', s.last_seen > now()-interval '15 seconds', 'task_id', j.task_id) FROM worker_slots s LEFT JOIN jobs j ON j.worker_id=s.id AND j.state='leased' AND j.lease_until>now() ORDER BY s.kind,s.id"
    ).fetch_all(&pool).await?;
    let control = sqlx::query_scalar::<_, Value>(
        "SELECT to_jsonb(c) - 'singleton' FROM orchestration_control c",
    )
    .fetch_one(&pool)
    .await?;
    let jobs = sqlx::query_scalar::<_, Value>(
        "SELECT jsonb_build_object('kind',kind,'state',state,'count',count(*)) FROM jobs GROUP BY kind,state ORDER BY kind,state"
    ).fetch_all(&pool).await?;
    let usage = sqlx::query_scalar::<_, Value>(
        "SELECT jsonb_build_object('area',area,'profile',kind,'actual_cents',sum(actual_cents),'unpriced_runs',count(*) FILTER (WHERE actual_cents IS NULL),'reserved_cents',sum(reserved_cents)) FROM usage_ledger WHERE created_at>=date_trunc('month',now(),'America/Sao_Paulo') GROUP BY area,kind"
    ).fetch_all(&pool).await?;
    Ok(Json(
        json!({"workers":workers,"control":control,"jobs":jobs,"usage":usage}),
    ))
}

#[derive(Deserialize)]
struct LogFilters {
    profile: Option<String>,
    task_id: Option<Uuid>,
}

async fn agent_logs(
    Extension(pool): Extension<PgPool>,
    Extension(actor): Extension<Actor>,
    Query(filters): Query<LogFilters>,
) -> Result<Json<Value>, HubError> {
    if !actor.is_admin {
        return Err(FORBIDDEN);
    }
    if filters
        .profile
        .as_deref()
        .is_some_and(|profile| !["spec", "dev", "qa", "ci", "merge"].contains(&profile))
    {
        return Err(INVALID);
    }
    let logs: Vec<Value> = sqlx::query_scalar(
        "SELECT to_jsonb(l) || jsonb_build_object('task_code',t.code)
         FROM agent_operational_logs l JOIN tasks t ON t.id=l.task_id
         WHERE l.created_at >= now() - interval '7 days' AND ($1::text IS NULL OR l.profile=$1)
           AND ($2::uuid IS NULL OR l.task_id=$2)
         ORDER BY l.created_at DESC,l.id DESC LIMIT 120",
    )
    .bind(filters.profile)
    .bind(filters.task_id)
    .fetch_all(&pool)
    .await?;
    Ok(Json(json!({"logs":logs})))
}

pub async fn prune_agent_logs(pool: &PgPool) -> Result<u64, sqlx::Error> {
    sqlx::query("DELETE FROM agent_operational_logs WHERE created_at < now() - interval '7 days'")
        .execute(pool)
        .await
        .map(|result| result.rows_affected())
}

pub async fn maintain_agent_logs(pool: PgPool) {
    let mut interval = tokio::time::interval(Duration::from_secs(3600));
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        interval.tick().await;
        if let Err(error) = prune_agent_logs(&pool).await {
            tracing::warn!(code=?error.as_database_error().and_then(sqlx::error::DatabaseError::code), "A limpeza de logs será repetida na próxima hora");
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AdminInput {
    paused: bool,
    publishing_paused: bool,
    reason: String,
}

async fn admin_update(
    Extension(pool): Extension<PgPool>,
    Extension(actor): Extension<Actor>,
    Json(input): Json<AdminInput>,
) -> Result<Json<Value>, HubError> {
    if !actor.is_admin {
        return Err(FORBIDDEN);
    }
    if !valid_text(&input.reason, 500) {
        return Err(INVALID);
    }
    let mut tx = pool.begin().await?;
    let control = sqlx::query_scalar::<_, Value>(
        "UPDATE orchestration_control c SET paused=$1,publishing_paused=$2,actor_id=$3,reason=$4,updated_at=now() RETURNING to_jsonb(c) - 'singleton'",
    ).bind(input.paused).bind(input.publishing_paused).bind(actor.id).bind(input.reason.trim()).fetch_one(&mut *tx).await?;
    sqlx::query("INSERT INTO orchestration_audit(actor_id,action,reason,details) VALUES($1,'control',$2,$3)")
        .bind(actor.id).bind(input.reason.trim()).bind(&control).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(control))
}

fn is_real(name: &str) -> bool {
    env::var(name).is_ok_and(|value| value == "real")
}

fn enabled(name: &str) -> bool {
    env::var(name).is_ok_and(|value| value == "true")
}

fn money(value: &str) -> Option<i32> {
    let (whole, cents) = value.split_once('.').unwrap_or((value, ""));
    if whole.is_empty()
        || cents.len() > 2
        || !whole.bytes().all(|digit| digit.is_ascii_digit())
        || !cents.bytes().all(|digit| digit.is_ascii_digit())
    {
        return None;
    }
    let whole: i32 = whole.parse().ok()?;
    let cents: i32 = format!("{cents:0<2}").parse().ok()?;
    whole.checked_mul(100)?.checked_add(cents)
}

fn env_money(key: &str, default: i32) -> i32 {
    env::var(key)
        .ok()
        .and_then(|value| money(&value))
        .filter(|value| *value > 0)
        .unwrap_or(default)
}

#[derive(Clone)]
struct Claimed {
    id: Uuid,
    revision: i32,
    fence: i64,
    attempts: i32,
    task: Value,
    worker: String,
    profile: String,
}

enum Step {
    Complete(Value),
    Poll(Value),
    Republish(Value),
    Rework(ReviewTarget, &'static str, Value),
    Blocked(&'static str),
    Rejected(&'static str, Value),
    NeedsPlatform(Value),
    Failed(&'static str),
    GatewayRejected { blocked: bool, result: Value },
    Transient,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ReviewTarget {
    Development,
    Specification,
}

impl Step {
    fn rework(reason: &'static str, details: Value) -> Self {
        Self::Rework(ReviewTarget::Development, reason, details)
    }
}

async fn permitted(
    tx: &mut Transaction<'_, Postgres>,
    task: &Value,
    id: Uuid,
    revision: i32,
) -> Result<bool, HubError> {
    let requester = uuid(task, "requester_id")?;
    let area = task["area"].as_str().ok_or(INVALID)?;
    Ok(sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS(SELECT 1 FROM users WHERE id=$1 AND active AND (role='admin' OR (role='keyuser' AND area=$2)))
         AND EXISTS(SELECT 1 FROM task_revisions WHERE task_id=$3 AND revision=$4 AND approved_at IS NOT NULL)",
    ).bind(requester).bind(area).bind(id).bind(revision).fetch_one(&mut **tx).await?)
}

async fn reserve(
    tx: &mut Transaction<'_, Postgres>,
    id: Uuid,
    revision: i32,
    profile: &str,
    fence: i64,
    task: &Value,
) -> Result<bool, HubError> {
    let area = task["area"].as_str().ok_or(INVALID)?;
    sqlx::query("SELECT pg_advisory_xact_lock(11429101)")
        .execute(&mut **tx)
        .await?;
    let amount = env_money("MAX_AGENT_CALL_COST_USD", 50);
    let task_cap = task["budget_cents"].as_i64().ok_or(INVALID)?;
    let area_cap = env_money("MAX_AREA_DAILY_COST_USD", 300) as i64;
    let daily_cap = env_money("MAX_DAILY_COST_USD", 1000) as i64;
    let monthly_cap = env_money("MAX_MONTHLY_COST_USD", 7000) as i64;
    let allowed = sqlx::query_scalar::<_, bool>(
        "SELECT
            COALESCE(sum(cost) FILTER (WHERE task_id=$1),0) + $3 <= $4
            AND COALESCE(sum(cost) FILTER (WHERE area=$2 AND today),0) + $3 <= $5
            AND COALESCE(sum(cost) FILTER (WHERE today),0) + $3 <= $6
            AND COALESCE(sum(cost) FILTER (WHERE this_month),0) + $3 <= $7
        FROM (
            SELECT task_id,area,COALESCE(actual_cents,reserved_cents) AS cost,
                created_at>=date_trunc('day',now(),'America/Sao_Paulo') AS today,
                created_at>=date_trunc('month',now(),'America/Sao_Paulo') AS this_month
              FROM usage_ledger WHERE task_id=$1 OR created_at>=date_trunc('month',now(),'America/Sao_Paulo')
              UNION ALL
              SELECT NULL::uuid,area,ceil(COALESCE(actual_micros,reserved_micros)::numeric/10000),
                  created_at>=date_trunc('day',now(),'America/Sao_Paulo'), true
              FROM llm_usage WHERE created_at>=date_trunc('month',now(),'America/Sao_Paulo')
        ) counted",
    ).bind(id).bind(area).bind(i64::from(amount)).bind(task_cap).bind(area_cap).bind(daily_cap).bind(monthly_cap)
     .fetch_one(&mut **tx).await?;
    if allowed {
        sqlx::query("INSERT INTO usage_ledger(task_id,revision,kind,fence,area,reserved_cents) VALUES($1,$2,$3,$4,$5,$6)")
            .bind(id).bind(revision).bind(profile).bind(fence).bind(area).bind(amount).execute(&mut **tx).await?;
    }
    Ok(allowed)
}

async fn claim(pool: &PgPool, profile: &str, worker: &str) -> Result<Option<Claimed>, HubError> {
    sqlx::query("INSERT INTO worker_slots(id,kind) VALUES($1,$2) ON CONFLICT(id) DO UPDATE SET last_seen=now()")
        .bind(worker).bind(profile).execute(pool).await?;
    let mut tx = pool.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock(17481,1)")
        .execute(&mut *tx)
        .await?;
    let controls = sqlx::query("SELECT paused,publishing_paused FROM orchestration_control")
        .fetch_one(&mut *tx)
        .await?;
    if controls.get::<bool, _>("paused")
        || (matches!(profile, "ci" | "merge") && controls.get::<bool, _>("publishing_paused"))
    {
        return Ok(None);
    }
    let limit = match profile {
        "dev" => env_limit("DEV_WORKERS", 2, 8),
        "qa" => env_limit("QA_WORKERS", 1, 4),
        "spec" | "ci" | "merge" => 1,
        _ => return Ok(None),
    };
    let occupancy: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM jobs WHERE kind=$1 AND state='leased' AND lease_until>now()",
    )
    .bind(profile)
    .fetch_one(&mut *tx)
    .await?;
    if occupancy >= i64::from(limit) {
        return Ok(None);
    }

    let auto_merge = enabled("AUTO_MERGE_LOW_RISK");
    let next = sqlx::query(
        "SELECT j.task_id, j.revision, j.fence, j.attempts FROM jobs j JOIN tasks t ON t.id=j.task_id AND t.revision=j.revision
         WHERE j.kind=$1 AND NOT t.dispatch_held
         AND ($1<>'dev' OR t.dispatch_worker IS NULL OR t.dispatch_worker=$4 OR NOT EXISTS(
             SELECT 1 FROM worker_slots w WHERE w.id=t.dispatch_worker AND w.last_seen>now()-interval '1 minute'))
         AND ((j.state='queued' AND j.available_at<=now()) OR (j.state='leased' AND j.lease_until<=now()))
         AND CASE $1
             WHEN 'spec' THEN t.kind='generated_app' AND t.status IN ('SPEC_QUEUED','SPECIFYING','CHANGES_REQUESTED')
             WHEN 'dev' THEN t.status IN ('READY','CHANGES_REQUESTED','PLANNING','DEVELOPING') AND NOT EXISTS(
                SELECT 1 FROM area_locks l WHERE l.area=t.area AND l.owner_task_id!=t.id)
             WHEN 'qa' THEN t.status IN ('QA_QUEUED','QA_REVIEW')
             WHEN 'ci' THEN t.status IN ('PR_OPEN','CI_RUNNING')
             WHEN 'merge' THEN t.status='MERGING' OR (t.status='MERGE_READY' AND (
                t.mode='mock' OR (t.risk='low' AND ($2 OR ($3 AND t.kind='generated_app'))) OR EXISTS(
                    SELECT 1 FROM task_approvals a JOIN users u ON u.id=a.actor_id AND u.active AND u.role='admin'
                    WHERE a.task_id=t.id AND a.revision=t.revision AND a.qa_hash=t.qa_hash AND a.head_sha=t.head_sha
                )
             ))
             ELSE false END
         ORDER BY (t.dispatch_requested_at IS NOT NULL) DESC, t.dispatch_requested_at,
                  CASE t.priority WHEN 'high' THEN 20 WHEN 'normal' THEN 10 ELSE 0 END
                   + EXTRACT(EPOCH FROM (now()-j.available_at))/300 DESC,
                  j.available_at,j.task_id
         FOR UPDATE OF t,j SKIP LOCKED LIMIT 1",
    ).bind(profile).bind(auto_merge).bind(enabled("AUTO_MERGE_GENERATED_APPS")).bind(worker).fetch_optional(&mut *tx).await?;
    let Some(row) = next else {
        return Ok(None);
    };
    let id: Uuid = row.get("task_id");
    let revision: i32 = row.get("revision");
    let fence = row.get::<i64, _>("fence") + 1;
    let attempts = row.get::<i32, _>("attempts") + 1;
    let mut task = load_task(&mut tx, id).await?;
    let current = status(&task);
    let blocked = if current == "MERGING" {
        None
    } else if !permitted(&mut tx, &task, id, revision).await? {
        Some("A permissão do solicitante ou a aprovação da revisão foi revogada")
    } else if attempts > 4 {
        Some("Tentativas esgotadas após perda de comunicação com o worker")
    } else if matches!(profile, "spec" | "dev" | "qa")
        && !(task["kind"] == generated::KIND && profile == "qa")
        && is_real("LLM_MODE")
        && !reserve(&mut tx, id, revision, profile, fence, &task).await?
    {
        Some("Limite interno de orçamento atingido")
    } else {
        None
    };
    if let Some(reason) = blocked {
        invalidate_jobs(&mut tx, id).await?;
        transition(&mut tx, id, None, current, "BLOCKED", reason, json!({})).await?;
        tx.commit().await?;
        return Ok(None);
    }
    if profile == "dev" {
        let area = task["area"].as_str().ok_or(INVALID)?;
        sqlx::query(
            "INSERT INTO area_locks(area,owner_task_id) VALUES($1,$2) ON CONFLICT(area) DO NOTHING",
        )
        .bind(area)
        .bind(id)
        .execute(&mut *tx)
        .await?;
    }
    sqlx::query("UPDATE jobs SET state='leased', fence=$4,attempts=$5,lease_until=now()+interval '45 seconds',worker_id=$6 WHERE task_id=$1 AND revision=$2 AND kind=$3")
        .bind(id).bind(revision).bind(profile).bind(fence).bind(attempts).bind(worker).execute(&mut *tx).await?;
    sqlx::query("UPDATE runs SET completed_at=now(),result=jsonb_build_object('state','lease_expired') WHERE task_id=$1 AND revision=$2 AND kind=$3 AND completed_at IS NULL")
        .bind(id).bind(revision).bind(profile).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO runs(task_id,revision,kind,fence,worker_id,skill_hash) VALUES($1,$2,$3,$4,$5,$6)")
        .bind(id).bind(revision).bind(profile).bind(fence).bind(worker).bind(digest(SKILL)).execute(&mut *tx).await?;
    sqlx::query("UPDATE tasks SET dispatch_worker=NULL, dispatch_requested_at=NULL WHERE id=$1 AND dispatch_requested_at IS NOT NULL")
        .bind(id).execute(&mut *tx).await?;

    match (profile, current) {
        ("spec", "SPEC_QUEUED" | "CHANGES_REQUESTED") => {
            transition(
                &mut tx,
                id,
                None,
                current,
                "SPECIFYING",
                "Agente de especificação assumiu a tarefa",
                json!({"worker":worker}),
            )
            .await?;
        }
        ("dev", "READY" | "CHANGES_REQUESTED") => {
            let branch = task_branch(&task).ok_or(INVALID)?;
            sqlx::query("UPDATE tasks SET branch=$2 WHERE id=$1")
                .bind(id)
                .bind(branch)
                .execute(&mut *tx)
                .await?;
            transition(
                &mut tx,
                id,
                None,
                current,
                "PLANNING",
                "Worker Dev atribuído",
                json!({"worker":worker,"skill_hash":digest(SKILL)}),
            )
            .await?;
            transition(
                &mut tx,
                id,
                None,
                "PLANNING",
                "DEVELOPING",
                "Critérios e caminhos validados",
                json!({"paths":task["spec"]["allowed_paths"]}),
            )
            .await?;
        }
        ("qa", "QA_QUEUED") => {
            transition(
                &mut tx,
                id,
                None,
                current,
                "QA_REVIEW",
                "QA recebeu o artefato",
                json!({"worker":worker}),
            )
            .await?
        }
        ("ci", "PR_OPEN") => {
            transition(
                &mut tx,
                id,
                None,
                current,
                "CI_RUNNING",
                "Gateway iniciou publicação e verificação de checks",
                json!({}),
            )
            .await?
        }
        ("merge", "MERGE_READY") => {
            transition(
                &mut tx,
                id,
                None,
                current,
                "MERGING",
                "Gateway iniciou a verificação final",
                json!({}),
            )
            .await?
        }
        _ => {}
    }
    task = load_task(&mut tx, id).await?;
    if matches!(profile, "spec" | "dev") && task["review_cycle"].as_u64().unwrap_or(0) > 0 {
        let feedback: Option<Value> = sqlx::query_scalar(
            "SELECT jsonb_build_object('reason',reason,'details',details) FROM task_events WHERE task_id=$1 AND revision=$2 AND status='CHANGES_REQUESTED' AND (actor_id IS NULL OR details ? 'comment') ORDER BY id DESC LIMIT 1",
        ).bind(id).bind(revision).fetch_optional(&mut *tx).await?;
        task["feedback"] = feedback.unwrap_or(Value::Null);
    }
    tx.commit().await?;
    Ok(Some(Claimed {
        id,
        revision,
        fence,
        attempts,
        task,
        worker: worker.to_owned(),
        profile: profile.to_owned(),
    }))
}

async fn renew(pool: &PgPool, claim: &Claimed) -> Result<bool, HubError> {
    let mut tx = pool.begin().await?;
    let job = sqlx::query("SELECT 1 FROM jobs WHERE task_id=$1 AND revision=$2 AND kind=$3 AND fence=$4 AND state='leased' AND lease_until>now()")
        .bind(claim.id).bind(claim.revision).bind(&claim.profile).bind(claim.fence).fetch_optional(&mut *tx).await?;
    if job.is_none() {
        return Ok(false);
    }
    // A real merge request may have completed before the response arrived.
    if !(claim.profile == "merge" && claim.task["mode"] == "real")
        && !permitted(&mut tx, &claim.task, claim.id, claim.revision).await?
    {
        return Ok(false);
    }
    let renewed = sqlx::query("UPDATE jobs SET lease_until=now()+interval '45 seconds' WHERE task_id=$1 AND revision=$2 AND kind=$3 AND fence=$4 AND state='leased' AND lease_until>now()")
        .bind(claim.id).bind(claim.revision).bind(&claim.profile).bind(claim.fence).execute(&mut *tx).await?.rows_affected();
    sqlx::query("UPDATE worker_slots SET last_seen=now() WHERE id=$1")
        .bind(&claim.worker)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(renewed == 1)
}

fn canonical_artifact(kind: &str, broken: bool) -> Option<Value> {
    let (area, _, path, _) = catalog(kind)?;
    let proof = match (area, broken) {
        ("comercial", true) => include_str!("../../skills/templates/invoice-dashboard.tsx")
            .replace("refresh={30}", "refresh={999}"),
        ("comercial", false) => {
            include_str!("../../skills/templates/invoice-dashboard.tsx").to_owned()
        }
        _ => include_str!("../../skills/templates/purchase-export.json").to_owned(),
    };
    Some(json!({"path":path,"content":proof,"sha256":digest(&proof)}))
}

pub(crate) fn valid_artifact(kind: &str, artifact: &Value) -> bool {
    if kind == generated::KIND {
        generated::valid_artifact(artifact)
    } else {
        canonical_artifact(kind, false).is_some_and(|expected| expected == *artifact)
    }
}

fn simulation_delay() -> Duration {
    Duration::from_millis(env_limit("HUB_MOCK_STEP_MS", 800, 30000) as u64)
}

pub(crate) fn task_branch(task: &Value) -> Option<String> {
    let area = task["area"].as_str()?;
    let id = Uuid::parse_str(task["id"].as_str()?).ok()?;
    let revision = task["revision"].as_u64()?;
    let mut branch = format!("agents/{area}/{id}-r{revision}");
    if task["kind"] == generated::KIND
        && let Some(cycle) = task["review_cycle"].as_u64().filter(|cycle| *cycle > 0)
    {
        branch.push_str(&format!("-c{cycle}"));
    }
    if task["kind"] == generated::KIND
        && let Some(attempt) = task["publication_attempt"]
            .as_u64()
            .filter(|attempt| *attempt > 0)
    {
        branch.push_str(&format!("-p{attempt}"));
    }
    Some(branch)
}

async fn execute(pool: &PgPool, claim: &Claimed) -> Step {
    let kind = claim.task["kind"].as_str().unwrap_or("");
    if claim.profile == "spec" && kind == generated::KIND {
        let area = claim.task["area"].as_str().unwrap_or_default();
        let Ok(mirror) = mirror::pool() else {
            return Step::Blocked("Configure a conexão de leitura com o espelho");
        };
        let Ok(schema) = mirror::schema(&mirror, area).await else {
            return Step::Transient;
        };
        let Ok(existing) = generated::area_extensions(pool, area, claim.id).await else {
            return Step::Transient;
        };
        let mut task = claim.task.clone();
        task["area_extensions"] = json!(existing);
        match crate::llm::specify_app(&task, schema).await {
            Ok(plan) if plan["outcome"] == "ready" => return Step::Complete(plan),
            Ok(plan) if plan["outcome"] == "needs_platform" => {
                return Step::NeedsPlatform(
                    json!({"usage":plan["usage"],"actual_micros":plan["actual_micros"],"review":review_note(&plan)}),
                );
            }
            Ok(plan) => {
                return Step::Rejected(
                    "A especificação técnica identificou uma restrição de escopo",
                    json!({"usage":plan["usage"],"actual_micros":plan["actual_micros"],"review":review_note(&plan)}),
                );
            }
            Err(_) => return Step::Transient,
        }
    }
    if kind == generated::KIND && matches!(claim.profile.as_str(), "dev" | "qa") {
        return execute_generated(pool, claim).await;
    }
    if !is_real("LLM_MODE") && claim.task["mode"] == "mock" {
        tokio::time::sleep(simulation_delay()).await;
    }
    match claim.profile.as_str() {
        "dev" => {
            let broken = !is_real("LLM_MODE")
                && enabled("HUB_MOCK_QA_FAIL_FIRST")
                && kind == "invoice_dashboard"
                && claim.task["review_cycle"] == 0;
            let Some(artifact) = canonical_artifact(kind, broken) else {
                return Step::Blocked("Extensão fora do catálogo");
            };
            let mut evidence = json!({
                "artifact":artifact,"summary":"Artefato criado pelo catálogo de extensões",
                "tests":[{"name":"artefato corresponde ao catálogo aprovado","success":valid_artifact(kind,&artifact)}],
                "usage":null,
            });
            if is_real("LLM_MODE") {
                match agent_review(claim, &artifact).await {
                    Ok(review) => {
                        evidence["usage"] = review["usage"].clone();
                        evidence["actual_micros"] = review["actual_micros"].clone();
                        evidence["review"] = review_note(&review);
                        if review["outcome"] != "success" {
                            return Step::rework(
                                "Dev identificou requisitos fora da extensão disponível",
                                evidence,
                            );
                        }
                    }
                    Err(step) => return step,
                }
            }
            Step::Complete(evidence)
        }
        "qa" => {
            if !valid_artifact(kind, &claim.task["artifact"]) {
                return Step::rework(
                    "QA reprovou o artefato: requisito ou caminho divergente",
                    json!({
                        "tests":[{"name":"comparar caminho, conteúdo e SHA-256","success":false}],
                        "findings":[{"severity":"high","description":"Artefato difere do catálogo aprovado","remediation":"Regenerar a extensão com o catálogo atual"}],
                    }),
                );
            }
            let mut evidence = json!({
                "patch_hash":claim.task["artifact"]["sha256"],
                "tests":[{"name":"comparar caminho, conteúdo e SHA-256","success":true}],
                "usage":null,
            });
            if is_real("LLM_MODE") {
                match agent_review(claim, &claim.task["artifact"]).await {
                    Ok(review) => {
                        evidence["usage"] = review["usage"].clone();
                        evidence["actual_micros"] = review["actual_micros"].clone();
                        evidence["review"] = review_note(&review);
                        if review["outcome"] != "approved" {
                            return Step::rework(
                                "QA solicitou revisão dos critérios de aceite",
                                evidence,
                            );
                        }
                    }
                    Err(step) => return step,
                }
            }
            Step::Complete(evidence)
        }
        "ci" | "merge" => {
            if !valid_artifact(kind, &claim.task["artifact"])
                || claim.task["qa_hash"] != claim.task["artifact"]["sha256"]
            {
                return Step::Blocked("O artefato atual não corresponde à aprovação de QA");
            }
            if claim.task["mode"] == "real" {
                if !is_real("GITHUB_MODE") {
                    return Step::Blocked("A integração GitHub real está desativada");
                }
                let mut task = claim.task.clone();
                task["gateway_fence"] = json!(claim.fence);
                return match crate::github::step(pool, &claim.profile, task).await {
                    Ok(result) => match result["state"].as_str() {
                        Some("pending") => Step::Poll(result),
                        Some("passed") if claim.profile == "ci" => Step::Complete(result),
                        Some("merged") if claim.profile == "merge" => Step::Complete(result),
                        Some("rework") if claim.profile == "ci" && kind == generated::KIND => {
                            Step::rework("CI do PR solicitou correções", result)
                        }
                        Some("rebase") if kind == generated::KIND => Step::Republish(result),
                        Some("failed" | "blocked") => Step::GatewayRejected {
                            blocked: result["state"] == "blocked",
                            result,
                        },
                        _ => Step::Transient,
                    },
                    Err(error) => {
                        tracing::warn!(task_id=%claim.id, profile=%claim.profile, %error, "Falha na etapa GitHub");
                        Step::Transient
                    }
                };
            }
            if claim.profile == "ci" {
                if enabled("HUB_MOCK_CI_FAIL") {
                    return Step::Failed("Check obrigatório reprovado pela simulação");
                }
                let artifact_hash = claim.task["artifact"]["sha256"].as_str().unwrap_or("");
                return Step::Complete(json!({
                    "base_sha":format!("mock-{}",&digest("mock main")[..12]),
                    "head_sha":format!("mock-{}",&artifact_hash[..12]),
                    "pr_number":mock_pr_number(claim.id),
                    "details":{"check":"ci","conclusion":"success","mode":"mock"},
                }));
            }
            Step::Complete(json!({
                "merged_sha":format!("mock-{}",&digest(&claim.task["head_sha"].to_string())[..12]),
                "details":{"check":"main","conclusion":"success","mode":"mock"},
            }))
        }
        _ => Step::Blocked("Perfil não reconhecido"),
    }
}

async fn execute_generated(pool: &PgPool, claim: &Claimed) -> Step {
    let area = claim.task["area"].as_str().unwrap_or_default();
    let Ok(requester) = uuid(&claim.task, "requester_id") else {
        return Step::Blocked("Solicitante inválido");
    };
    let Ok((role, branches)) = sqlx::query_as::<_, (String, Vec<String>)>(
        "SELECT role,branches FROM users WHERE id=$1 AND active",
    )
    .bind(requester)
    .fetch_one(pool)
    .await
    else {
        return Step::Blocked("O solicitante está indisponível");
    };
    let branches = if role == "keyuser" {
        match mirror::branches().await {
            Ok(branches) => branches,
            Err(_) => return Step::Transient,
        }
    } else {
        branches
    };
    match claim.profile.as_str() {
        "dev" => {
            if !is_real("LLM_MODE") {
                return Step::Blocked("Ative o modo OpenAI real para gerar o código");
            }
            let Ok(mirror) = mirror::pool() else {
                return Step::Blocked("Configure a conexão de leitura com o espelho");
            };
            let schema = match mirror::schema(&mirror, area).await {
                Ok(schema) => schema,
                Err(mirror::MirrorError::Forbidden) => {
                    return Step::Blocked("Não há dados do espelho autorizados para esta área");
                }
                Err(_) => return Step::Transient,
            };
            let Ok(existing) = generated::area_extensions(pool, area, claim.id).await else {
                return Step::Transient;
            };
            let mut task = claim.task.clone();
            task["area_extensions"] = json!(existing);
            let Ok(review) = crate::llm::generate_app(task, schema).await else {
                return Step::Transient;
            };
            let mut evidence = json!({"usage":review["usage"],"actual_micros":review["actual_micros"],"review":review_note(&review)});
            if review["outcome"] == "blocked" {
                return Step::Rejected(
                    "O Dev identificou uma alteração fora do escopo permitido",
                    evidence,
                );
            }
            if matches!(
                review["outcome"].as_str(),
                Some("needs_specification" | "needs_platform")
            ) {
                return Step::Rework(
                    ReviewTarget::Specification,
                    "Dev devolveu a tarefa para revisão da especificação técnica",
                    evidence,
                );
            }
            let artifact = match generated::artifact(&claim.task, review["app"].clone()) {
                Ok(artifact) => artifact,
                Err(reason) => return Step::rework(reason, evidence),
            };
            if let Err(reason) = generated::check(&claim.task, &artifact, &branches).await {
                return Step::rework(reason, evidence);
            }
            evidence["artifact"] = artifact;
            evidence["tests"] = json!([
                {"name":"Compilar consultas com o escopo autorizado","success":true},
                {"name":"Executar os SELECTs no espelho e validar a tela e o código da extensão","success":true}
            ]);
            Step::Complete(evidence)
        }
        "qa" => {
            let artifact = &claim.task["artifact"];
            if let Err(reason) = generated::check(&claim.task, artifact, &branches).await {
                return Step::rework(reason, json!({}));
            }
            Step::Complete(json!({
                "patch_hash":artifact["sha256"],
                "tests":[
                    {"name":"Confere a identidade da revisão e do código gerado","success":true},
                    {"name":"Reexecuta as consultas com o acesso do solicitante","success":true},
                    {"name":"Verifica dados e categorias exigidos pelos componentes do portal","success":true}
                ]
            }))
        }
        _ => Step::Blocked("Perfil inválido para integração local"),
    }
}

fn mock_pr_number(id: Uuid) -> u64 {
    u64::from(id.as_fields().0) + 1
}

async fn agent_review(claim: &Claimed, artifact: &Value) -> Result<Value, Step> {
    let request = json!({
        "kind":claim.task["kind"], "spec":claim.task["spec"], "title":claim.task["title"],
        "description":claim.task["description"], "revision":claim.revision,
        "manifest":artifact, "review_cycle":claim.task["review_cycle"], "skill_hash":digest(SKILL),
        "feedback":claim.task["feedback"],
    });
    match crate::llm::agent(&claim.profile, request, SKILL).await {
        Ok(result) => Ok(result),
        Err(_) => Err(Step::Transient),
    }
}

fn review_note(review: &Value) -> Value {
    fn excerpt(value: &Value) -> Option<String> {
        let text = value.as_str()?.trim();
        let lowered = text.to_ascii_lowercase();
        if [
            "sk-",
            "ghp_",
            "gho_",
            "github_pat_",
            "begin private key",
            "bearer ",
        ]
        .iter()
        .any(|marker| lowered.contains(marker))
        {
            return Some("Trecho omitido por conter formato de credencial".into());
        }
        Some(
            text.chars()
                .filter(|character| !character.is_control())
                .take(400)
                .collect(),
        )
    }
    let findings: Vec<String> = review["findings"]
        .as_array()
        .into_iter()
        .flatten()
        .take(5)
        .filter_map(excerpt)
        .collect();
    json!({"summary":excerpt(&review["summary"]),"findings":findings})
}

pub async fn authorize_gateway(pool: &PgPool, task: &Value, profile: &str) -> bool {
    let Ok(id) = uuid(task, "id") else {
        return false;
    };
    let Some(fence) = task["gateway_fence"].as_i64() else {
        return false;
    };
    sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS(SELECT 1
            FROM tasks t
            JOIN users u ON u.id=t.requester_id
            JOIN jobs j ON j.task_id=t.id AND j.revision=t.revision
            JOIN task_revisions r ON r.task_id=t.id AND r.revision=t.revision
            CROSS JOIN orchestration_control c
            WHERE t.id=$1 AND t.revision=$2 AND j.kind=$3 AND j.fence=$4
            AND j.state='leased' AND j.lease_until>now() AND u.active
            AND NOT c.paused AND NOT c.publishing_paused AND r.approved_at IS NOT NULL
            AND (u.role='admin' OR (u.role='keyuser' AND u.area=t.area))
            AND t.mode='real' AND t.qa_hash=t.artifact->>'sha256'
            AND (($3='ci' AND t.status='CI_RUNNING') OR ($3='merge' AND t.status='MERGING'
                AND ((t.risk='low' AND ($5 OR ($6 AND t.kind='generated_app'))) OR EXISTS(
                    SELECT 1 FROM task_approvals a JOIN users approver ON approver.id=a.actor_id AND approver.active AND approver.role='admin'
                    WHERE a.task_id=t.id AND a.revision=t.revision AND a.qa_hash=t.qa_hash AND a.head_sha=t.head_sha
                )))))",
    ).bind(id).bind(rev(task)).bind(profile).bind(fence).bind(enabled("AUTO_MERGE_LOW_RISK"))
    .bind(enabled("AUTO_MERGE_GENERATED_APPS"))
    .fetch_one(pool).await.unwrap_or(false)
}

async fn artifact(
    Extension(pool): Extension<PgPool>,
    Extension(actor): Extension<Actor>,
    Path(id): Path<Uuid>,
) -> Result<Json<Value>, HubError> {
    let task = sqlx::query_scalar::<_, Value>("SELECT to_jsonb(t) FROM tasks t WHERE id=$1")
        .bind(id)
        .fetch_one(&pool)
        .await?;
    readable(&actor, &task)?;
    if status(&task) != "DONE"
        || !valid_artifact(task["kind"].as_str().unwrap_or(""), &task["artifact"])
    {
        return Err(CONFLICT);
    }
    Ok(Json(task["artifact"].clone()))
}

async fn consume_usage(
    tx: &mut Transaction<'_, Postgres>,
    claim: &Claimed,
    result: &Value,
) -> Result<(), HubError> {
    if !is_real("LLM_MODE")
        || !matches!(claim.profile.as_str(), "spec" | "dev" | "qa")
        || (claim.task["kind"] == generated::KIND && claim.profile == "qa")
    {
        return Ok(());
    }
    let cents = result["actual_micros"]
        .as_i64()
        .filter(|value| *value >= 0)
        .and_then(|value| value.checked_add(9_999))
        .and_then(|value| i32::try_from(value / 10_000).ok());
    let usage = result["usage"].as_object().map(|usage| {
        let fields = [
            "input_tokens",
            "cached_input_tokens",
            "output_tokens",
            "reasoning_tokens",
            "total_tokens",
        ];
        Value::Object(
            fields
                .into_iter()
                .filter_map(|key| {
                    usage
                        .get(key)
                        .and_then(Value::as_u64)
                        .map(|count| (key.to_owned(), json!(count)))
                })
                .collect(),
        )
    });
    sqlx::query("UPDATE usage_ledger SET actual_cents=$5,usage=$6 WHERE task_id=$1 AND revision=$2 AND kind=$3 AND fence=$4")
        .bind(claim.id).bind(claim.revision).bind(&claim.profile).bind(claim.fence)
        .bind(cents).bind(usage).execute(&mut **tx).await?;
    sqlx::query("UPDATE tasks SET spent_cents=COALESCE((SELECT sum(actual_cents) FROM usage_ledger WHERE task_id=$1),0) WHERE id=$1")
        .bind(claim.id).execute(&mut **tx).await?;
    Ok(())
}

async fn github_metadata(
    tx: &mut Transaction<'_, Postgres>,
    id: Uuid,
    value: &Value,
) -> Result<(), HubError> {
    sqlx::query("UPDATE tasks SET base_sha=COALESCE($2,base_sha),head_sha=COALESCE($3,head_sha),pr_number=COALESCE($4,pr_number),pr_url=COALESCE($5,pr_url),merged_sha=COALESCE($6,merged_sha) WHERE id=$1")
        .bind(id).bind(value["base_sha"].as_str()).bind(value["head_sha"].as_str()).bind(value["pr_number"].as_i64())
        .bind(value["pr_url"].as_str()).bind(value["merged_sha"].as_str()).execute(&mut **tx).await?;
    Ok(())
}

async fn close_job(
    tx: &mut Transaction<'_, Postgres>,
    claim: &Claimed,
    result: &Value,
    retry_delay: Option<i32>,
    reset_attempts: bool,
) -> Result<(), HubError> {
    sqlx::query("UPDATE jobs SET state=CASE WHEN $5::integer IS NULL THEN 'complete' ELSE 'queued' END,worker_id=NULL,lease_until=NULL,available_at=now()+make_interval(secs=>COALESCE($5,0)::double precision),attempts=CASE WHEN $6 THEN 0 ELSE attempts END WHERE task_id=$1 AND revision=$2 AND kind=$3 AND fence=$4")
        .bind(claim.id).bind(claim.revision).bind(&claim.profile).bind(claim.fence).bind(retry_delay).bind(reset_attempts).execute(&mut **tx).await?;
    sqlx::query("UPDATE runs SET completed_at=now(),result=$5 WHERE task_id=$1 AND revision=$2 AND kind=$3 AND fence=$4")
        .bind(claim.id).bind(claim.revision).bind(&claim.profile).bind(claim.fence).bind(result).execute(&mut **tx).await?;
    Ok(())
}

async fn finish(pool: &PgPool, claim: &Claimed, step: Step) -> Result<(), HubError> {
    let id = claim.id;
    let mut tx = pool.begin().await?;
    let task = load_task(&mut tx, id).await?;
    let live = sqlx::query("SELECT 1 FROM jobs WHERE task_id=$1 AND revision=$2 AND kind=$3 AND fence=$4 AND state='leased' AND lease_until>now() FOR UPDATE")
       .bind(id).bind(claim.revision).bind(&claim.profile).bind(claim.fence).fetch_optional(&mut *tx).await?;
    if live.is_none() || rev(&task) != claim.revision {
        return Ok(());
    }
    let current = status(&task);
    let step = if !(claim.profile == "merge" && task["mode"] == "real")
        && !permitted(&mut tx, &task, id, claim.revision).await?
    {
        Step::Blocked("A permissão do solicitante foi revogada")
    } else {
        step
    };
    match step {
        Step::Complete(result) => {
            consume_usage(&mut tx, claim, &result).await?;
            close_job(&mut tx, claim, &result, None, false).await?;
            match claim.profile.as_str() {
                "spec" => {
                    let plan = json!({"summary":result["summary"],"implementation":result["implementation"],
                        "validation":result["validation"],"paths":task["spec"]["allowed_paths"]});
                    sqlx::query("UPDATE tasks SET technical_plan=$2 WHERE id=$1")
                        .bind(id)
                        .bind(&plan)
                        .execute(&mut *tx)
                        .await?;
                    transition(
                        &mut tx,
                        id,
                        None,
                        current,
                        "READY",
                        "Especificação técnica aprovada",
                        json!({"technical_plan":plan,"usage":result["usage"]}),
                    )
                    .await?;
                    enqueue(&mut tx, id, claim.revision, "dev").await?;
                }
                "dev" => {
                    sqlx::query("UPDATE tasks SET artifact=$2, qa_hash=NULL WHERE id=$1")
                        .bind(id)
                        .bind(&result["artifact"])
                        .execute(&mut *tx)
                        .await?;
                    transition(&mut tx, id, None, current, "QA_QUEUED", "Implementação encaminhada ao QA",
                        json!({"path":result["artifact"]["path"],"patch_hash":result["artifact"]["sha256"],"tests":result["tests"],"usage":result["usage"]})).await?;
                    enqueue(&mut tx, id, claim.revision, "qa").await?;
                }
                "qa" => {
                    sqlx::query("UPDATE tasks SET qa_hash=$2 WHERE id=$1")
                        .bind(id)
                        .bind(result["patch_hash"].as_str())
                        .execute(&mut *tx)
                        .await?;
                    if task["kind"] == generated::KIND && task["mode"] == "local" {
                        transition(
                            &mut tx,
                            id,
                            None,
                            current,
                            "DONE",
                            "Checks aprovados e extensão publicada no portal",
                            result,
                        )
                        .await?;
                    } else {
                        transition(
                            &mut tx,
                            id,
                            None,
                            current,
                            "PR_OPEN",
                            "QA aprovou os critérios e o hash",
                            result,
                        )
                        .await?;
                        enqueue(&mut tx, id, claim.revision, "ci").await?;
                    }
                }
                "ci" => {
                    if result["head_sha"].as_str().is_none()
                        || result["base_sha"].as_str().is_none()
                        || result["pr_number"].as_i64().is_none()
                    {
                        return Err(CONFLICT);
                    }
                    github_metadata(&mut tx, id, &result).await?;
                    transition(
                        &mut tx,
                        id,
                        None,
                        current,
                        "MERGE_READY",
                        "Checks do PR aprovados",
                        result["details"].clone(),
                    )
                    .await?;
                    enqueue(&mut tx, id, claim.revision, "merge").await?;
                }
                "merge" => {
                    if result["merged_sha"].as_str().is_none() {
                        return Err(CONFLICT);
                    }
                    github_metadata(&mut tx, id, &result).await?;
                    transition(&mut tx, id, None, current, "DONE", "Merge e checks da main confirmados",
                        json!({"checks":result["details"],"sha":result["merged_sha"],"next":"git pull --ff-only origin main"})).await?;
                }
                _ => return Err(INVALID),
            }
        }
        Step::Republish(result) => {
            close_job(&mut tx, claim, &result, None, false).await?;
            let mut next = task.clone();
            next["publication_attempt"] =
                json!(task["publication_attempt"].as_i64().unwrap_or(0) + 1);
            let branch = task_branch(&next).ok_or(INVALID)?;
            sqlx::query("UPDATE tasks SET branch=$2,publication_attempt=publication_attempt+1,base_sha=NULL,head_sha=NULL,pr_number=NULL,pr_url=NULL WHERE id=$1")
                .bind(id).bind(branch).execute(&mut *tx).await?;
            transition(
                &mut tx,
                id,
                None,
                current,
                "PR_OPEN",
                "Main atualizada, publicação refeita com o mesmo artefato aprovado",
                result["details"].clone(),
            )
            .await?;
            enqueue(&mut tx, id, claim.revision, "ci").await?;
        }
        Step::Poll(result) => {
            github_metadata(&mut tx, id, &result).await?;
            if claim.profile == "merge"
                && task["merged_sha"].is_null()
                && result["merged_sha"].is_string()
            {
                event(
                    &mut tx,
                    id,
                    None,
                    Some(current),
                    current,
                    "PR integrado; aguardando check da main",
                    json!({"sha":result["merged_sha"]}),
                )
                .await?;
            }
            let interval = env_limit("GITHUB_POLL_INTERVAL_SECONDS", 15, 300);
            close_job(&mut tx, claim, &result, Some(interval), true).await?;
        }
        Step::Rework(target, reason, mut details) => {
            consume_usage(&mut tx, claim, &details).await?;
            close_job(&mut tx, claim, &details, None, false).await?;
            if target == ReviewTarget::Specification {
                details["previous_technical_plan"] = task["technical_plan"].clone();
                sqlx::query("UPDATE tasks SET technical_plan=NULL,artifact=NULL WHERE id=$1")
                    .bind(id)
                    .execute(&mut *tx)
                    .await?;
                sqlx::query("DELETE FROM area_locks WHERE owner_task_id=$1")
                    .bind(id)
                    .execute(&mut *tx)
                    .await?;
            }
            transition(
                &mut tx,
                id,
                None,
                current,
                "CHANGES_REQUESTED",
                reason,
                details,
            )
            .await?;
            sqlx::query("UPDATE tasks SET review_cycle=review_cycle+1,qa_hash=NULL WHERE id=$1")
                .bind(id)
                .execute(&mut *tx)
                .await?;
            let rework: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM task_events WHERE task_id=$1 AND revision=$2 AND status='CHANGES_REQUESTED'
                 AND actor_id IS NULL AND id>COALESCE((SELECT max(id) FROM task_events WHERE task_id=$1 AND revision=$2
                    AND actor_id IS NOT NULL AND reason IN ('Correção solicitada','Reprocessamento autorizado')),0)"
            ).bind(id).bind(claim.revision).fetch_one(&mut *tx).await?;
            if claim.profile == "ci" && task["kind"] == generated::KIND {
                sqlx::query("UPDATE tasks SET base_sha=NULL,head_sha=NULL,pr_number=NULL,pr_url=NULL WHERE id=$1")
                    .bind(id).execute(&mut *tx).await?;
            }
            if rework <= i64::from(env_limit("MAX_REVIEW_CYCLES", 2, 5)) {
                let profile = match target {
                    ReviewTarget::Development => "dev",
                    ReviewTarget::Specification => {
                        transition(
                            &mut tx,
                            id,
                            None,
                            "CHANGES_REQUESTED",
                            "SPEC_QUEUED",
                            "Revisão técnica encaminhada à especificação",
                            json!({}),
                        )
                        .await?;
                        "spec"
                    }
                };
                enqueue(&mut tx, id, claim.revision, profile).await?;
            } else {
                transition(
                    &mut tx,
                    id,
                    None,
                    "CHANGES_REQUESTED",
                    "BLOCKED",
                    "Limite de revisões atingido",
                    json!({"automatic_reworks":rework}),
                )
                .await?;
            }
        }
        Step::Blocked(reason) => {
            close_job(&mut tx, claim, &json!({"error":reason}), None, false).await?;
            transition(&mut tx, id, None, current, "BLOCKED", reason, json!({})).await?;
        }
        Step::Failed(reason) => {
            close_job(&mut tx, claim, &json!({"error":reason}), None, false).await?;
            transition(&mut tx, id, None, current, "FAILED", reason, json!({})).await?;
        }
        Step::Rejected(reason, details) => {
            consume_usage(&mut tx, claim, &details).await?;
            close_job(&mut tx, claim, &details, None, false).await?;
            transition(&mut tx, id, None, current, "BLOCKED", reason, details).await?;
        }
        Step::NeedsPlatform(details) => {
            consume_usage(&mut tx, claim, &details).await?;
            close_job(&mut tx, claim, &details, None, false).await?;
            sqlx::query("UPDATE tasks SET technical_plan=NULL WHERE id=$1")
                .bind(id)
                .execute(&mut *tx)
                .await?;
            transition(
                &mut tx,
                id,
                None,
                current,
                "BACKLOG",
                "A tarefa precisa de uma capacidade adicional da plataforma",
                details,
            )
            .await?;
        }
        Step::GatewayRejected { blocked, result } => {
            github_metadata(&mut tx, id, &result).await?;
            close_job(&mut tx, claim, &result, None, false).await?;
            let (next, reason) = if blocked {
                (
                    "BLOCKED",
                    "O gateway GitHub recusou a publicação ou atualização",
                )
            } else {
                ("FAILED", "Os checks obrigatórios falharam")
            };
            transition(
                &mut tx,
                id,
                None,
                current,
                next,
                reason,
                result["details"].clone(),
            )
            .await?;
        }
        Step::Transient => {
            const REASON: &str =
                "Serviço externo indisponível ou tempo máximo de resposta excedido";
            if claim.attempts >= 4 && claim.profile != "merge" {
                close_job(&mut tx, claim, &json!({"error":REASON}), None, false).await?;
                transition(&mut tx, id, None, current, "BLOCKED", REASON, json!({})).await?;
            } else {
                // Merge can have taken effect before the connection failed; poll for reconciliation.
                let delay = (1_i32 << claim.attempts.clamp(1, 5))
                    + i32::from(Uuid::new_v4().as_bytes()[0] % 3);
                let delay = if claim.profile == "merge" {
                    delay.max(env_limit("GITHUB_POLL_INTERVAL_SECONDS", 15, 300))
                } else {
                    delay
                };
                close_job(
                    &mut tx,
                    claim,
                    &json!({"error":REASON}),
                    Some(delay),
                    claim.profile == "merge",
                )
                .await?;
                event(
                    &mut tx,
                    id,
                    None,
                    Some(current),
                    current,
                    REASON,
                    json!({"retry_in_seconds":delay}),
                )
                .await?;
            }
        }
    }
    tx.commit().await?;
    Ok(())
}

async fn run_claim(pool: &PgPool, claim: &Claimed) -> Result<(), HubError> {
    let mut action = std::pin::pin!(tokio::time::timeout(
        Duration::from_secs(100),
        execute(pool, claim)
    ));
    let mut heartbeat = tokio::time::interval(Duration::from_secs(4));
    heartbeat.tick().await;
    loop {
        tokio::select! {
            outcome = &mut action => return finish(pool, claim, outcome.unwrap_or(Step::Transient)).await,
            _ = heartbeat.tick() => {
                if !renew(pool, claim).await? {
                    return finish(pool, claim, Step::Blocked("Permissão ou execução cancelada")).await;
                }
            },
        }
    }
}

pub async fn worker_loop(pool: PgPool, profile: &str, index: u32) {
    let worker = format!("{profile}-{index}-{}", Uuid::new_v4().simple());
    loop {
        let result = match claim(&pool, profile, &worker).await {
            Ok(Some(claimed)) => run_claim(&pool, &claimed).await,
            Ok(None) => Ok(()),
            Err(error) => Err(error),
        };
        if let Err(error) = result {
            tracing::warn!(worker = %worker, message = %error.1, "Worker aguardará antes da próxima tentativa");
        }
        tokio::time::sleep(Duration::from_millis(600)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn test_actor(pool: &PgPool, area: &str) -> Actor {
        let id = Uuid::new_v4();
        sqlx::query("INSERT INTO users(id,username,name,role,area,branches,password_hash) VALUES($1,$2,'Local integration fixture','keyuser',$3,ARRAY['01'],'no-login-test-fixture')")
            .bind(id).bind(format!("hub-integration-{id}")).bind(area).execute(pool).await.unwrap();
        Actor {
            id,
            area: area.into(),
            can_write: true,
            is_admin: false,
        }
    }

    async fn ready(pool: &PgPool, actor: &Actor, kind: &str) -> Uuid {
        let draft = create_draft(
            pool,
            actor,
            "Teste da fila",
            "Ativar extensão sintética",
            kind,
        )
        .await
        .unwrap();
        let id = uuid(&draft, "id").unwrap();
        let nonce = uuid(&draft, "nonce").unwrap();
        let (first, second) = tokio::join!(
            submit_draft(pool, actor, id, 1, nonce),
            submit_draft(pool, actor, id, 1, nonce),
        );
        assert_eq!(status(&first.unwrap()), "READY");
        assert_eq!(status(&second.unwrap()), "READY");
        let jobs: i64 = sqlx::query_scalar("SELECT count(*) FROM jobs WHERE task_id=$1")
            .bind(id)
            .fetch_one(pool)
            .await
            .unwrap();
        assert_eq!(jobs, 1);
        id
    }

    async fn opened(pool: &PgPool, profile: &str, worker: &str, id: Uuid) -> Claimed {
        let result = claim(pool, profile, worker)
            .await
            .unwrap()
            .expect("job not claimed");
        assert_eq!(result.id, id);
        result
    }

    fn dev_result(kind: &str, broken: bool) -> Step {
        Step::Complete(json!({"artifact":canonical_artifact(kind,broken).unwrap(),"tests":[]}))
    }

    #[tokio::test]
    #[ignore = "requires a dedicated empty PostgreSQL database via HUB_TEST_DATABASE_URL"]
    async fn workflow_database_mock() {
        assert!(!is_real("GITHUB_MODE") && !is_real("LLM_MODE") && !enabled("HUB_MOCK_CI_FAIL"));
        let database =
            env::var("HUB_TEST_DATABASE_URL").expect("use a dedicated empty integration database");
        let pool = PgPool::connect(&database).await.unwrap();
        sqlx::migrate!().run(&pool).await.unwrap();
        let tasks: i64 = sqlx::query_scalar("SELECT count(*) FROM tasks")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(tasks, 0, "database must contain no tasks");
        let commercial = test_actor(&pool, "comercial").await;
        let purchases = test_actor(&pool, "compras").await;
        let hr = test_actor(&pool, "rh").await;
        let first = ready(&pool, &commercial, "invoice_dashboard").await;
        let second = ready(&pool, &purchases, "purchase_export").await;
        let queued = ready(&pool, &commercial, "invoice_dashboard").await;
        assert_eq!(
            request_task(&pool, &hr, first).await.unwrap_err().0,
            StatusCode::FORBIDDEN
        );

        let stale_dev = opened(&pool, "dev", "dev-a", first).await;
        let dev_b = opened(&pool, "dev", "dev-b", second).await;
        let running = request_task(&pool, &commercial, first).await.unwrap();
        assert_eq!(running["activity"]["active"], true);
        assert_eq!(running["activity"]["worker_id"], "dev-a");
        assert!(claim(&pool, "dev", "dev-extra").await.unwrap().is_none());
        sqlx::query(
            "UPDATE jobs SET lease_until=now()-interval '1 second' WHERE task_id=$1 AND kind='dev'",
        )
        .bind(first)
        .execute(&pool)
        .await
        .unwrap();
        let recovered = opened(&pool, "dev", "dev-c", first).await;
        assert!(recovered.fence > stale_dev.fence);
        finish(&pool, &stale_dev, dev_result("invoice_dashboard", false))
            .await
            .unwrap();
        assert_eq!(
            status(&request_task(&pool, &commercial, first).await.unwrap()),
            "DEVELOPING"
        );
        finish(&pool, &recovered, dev_result("invoice_dashboard", true))
            .await
            .unwrap();
        finish(&pool, &dev_b, dev_result("purchase_export", false))
            .await
            .unwrap();
        assert!(claim(&pool, "dev", "dev-extra").await.unwrap().is_none());

        let qa_a = opened(&pool, "qa", "qa-a", first).await;
        assert!(claim(&pool, "qa", "qa-extra").await.unwrap().is_none());
        let invalid = execute(&pool, &qa_a).await;
        assert!(matches!(invalid, Step::Rework(_, _, _)));
        finish(&pool, &qa_a, invalid).await.unwrap();
        assert_eq!(
            status(&request_task(&pool, &commercial, first).await.unwrap()),
            "CHANGES_REQUESTED"
        );
        let qa_b = opened(&pool, "qa", "qa-a", second).await;
        sqlx::query("UPDATE users SET active=false WHERE id=$1")
            .bind(purchases.id)
            .execute(&pool)
            .await
            .unwrap();
        finish(&pool, &qa_b, execute(&pool, &qa_b).await)
            .await
            .unwrap();
        assert_eq!(
            status(&request_task(&pool, &purchases, second).await.unwrap()),
            "BLOCKED"
        );

        let correction = opened(&pool, "dev", "dev-a", first).await;
        finish(&pool, &correction, dev_result("invoice_dashboard", false))
            .await
            .unwrap();
        let qa = opened(&pool, "qa", "qa-a", first).await;
        finish(&pool, &qa, execute(&pool, &qa).await).await.unwrap();
        let ci = opened(&pool, "ci", "ci-a", first).await;
        finish(&pool, &ci, execute(&pool, &ci).await).await.unwrap();
        let merge = opened(&pool, "merge", "merge-a", first).await;
        finish(&pool, &merge, execute(&pool, &merge).await)
            .await
            .unwrap();
        let task = request_task(&pool, &commercial, first).await.unwrap();
        assert_eq!(status(&task), "DONE");
        assert_eq!(task["activity"]["active"], false);
        assert_eq!(task["activity"]["profile"], "merge");
        assert!(task["merged_sha"].as_str().unwrap().starts_with("mock-"));
        let third = opened(&pool, "dev", "dev-a", queued).await;
        let actor = Extension(commercial);
        let _ = cancel(
            Extension(pool.clone()),
            actor.clone(),
            Path(queued),
            Json(ReasonInput {
                reason: "Cancelar teste".into(),
            }),
        )
        .await
        .unwrap();
        finish(&pool, &third, dev_result("invoice_dashboard", false))
            .await
            .unwrap();
        assert_eq!(
            status(&request_task(&pool, &actor.0, queued).await.unwrap()),
            "CANCELLED"
        );

        let interrupted: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM agent_operational_logs WHERE task_id=$1 AND event='interrupted'",
        )
        .bind(first)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(interrupted, 1);
        let runs_before: i64 = sqlx::query_scalar("SELECT count(*) FROM runs")
            .fetch_one(&pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO agent_operational_logs(task_id,revision,profile,worker_id,event,created_at)
            VALUES($1,1,'dev','test','started',now()-interval '8 days')").bind(first).execute(&pool).await.unwrap();
        assert_eq!(prune_agent_logs(&pool).await.unwrap(), 1);
        let runs_after: i64 = sqlx::query_scalar("SELECT count(*) FROM runs")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(runs_before, runs_after);

        let generated_id = ready(&pool, &actor.0, "invoice_dashboard").await;
        let generated_path = generated::artifact_path("comercial", generated_id);
        sqlx::query("UPDATE tasks SET kind='generated_app',mode='real',spec=jsonb_build_object('allowed_paths',$2::jsonb) WHERE id=$1")
            .bind(generated_id).bind(json!([generated_path])).execute(&pool).await.unwrap();
        let mut tx = pool.begin().await.unwrap();
        invalidate_jobs(&mut tx, generated_id).await.unwrap();
        transition(
            &mut tx,
            generated_id,
            None,
            "READY",
            "SPEC_QUEUED",
            "Aprovado no chat",
            json!({}),
        )
        .await
        .unwrap();
        enqueue(&mut tx, generated_id, 1, "spec").await.unwrap();
        tx.commit().await.unwrap();
        assert!(claim(&pool, "dev", "dev-a").await.unwrap().is_none());
        let spec = opened(&pool, "spec", "spec-a", generated_id).await;
        finish(&pool, &spec, Step::Complete(json!({
            "summary":"Contar notas","implementation":["Consultar SF2"],"validation":["Conferir contagem"]
        }))).await.unwrap();
        let dev = opened(&pool, "dev", "dev-a", generated_id).await;
        assert_eq!(
            dev.task["technical_plan"]["implementation"][0],
            "Consultar SF2"
        );
        let reason = "O plano não identifica a lista de filiais efetivas";
        finish(
            &pool,
            &dev,
            Step::Rework(
                ReviewTarget::Specification,
                "Revisar a especificação",
                json!({"review":{"summary":reason}}),
            ),
        )
        .await
        .unwrap();
        let queued = request_task(&pool, &actor.0, generated_id).await.unwrap();
        assert_eq!(status(&queued), "SPEC_QUEUED");
        assert!(queued["technical_plan"].is_null());
        assert!(claim(&pool, "dev", "dev-a").await.unwrap().is_none());
        let spec = opened(&pool, "spec", "spec-a", generated_id).await;
        assert_eq!(
            spec.task["feedback"]["details"]["review"]["summary"],
            reason
        );
        assert_eq!(
            spec.task["feedback"]["details"]["previous_technical_plan"]["implementation"][0],
            "Consultar SF2"
        );
        finish(
            &pool,
            &spec,
            Step::Complete(json!({
                "summary":"Contar notas das filiais efetivas",
                "implementation":["Usar filters.branch_ids"],
                "validation":["Conferir seleção de uma ou mais filiais"]
            })),
        )
        .await
        .unwrap();
        let dev = opened(&pool, "dev", "dev-a", generated_id).await;
        assert_eq!(
            dev.task["technical_plan"]["implementation"][0],
            "Usar filters.branch_ids"
        );
        let implementation = generated::artifact(&dev.task,json!({
            "title":"Contagem","default_days":30,"refresh_seconds":30,
            "widgets":[{"kind":"metric","title":"Notas","dataset":"notes","category":"","value":"quantity","format":"number"}],
            "datasets":[{"id":"notes","query":{"table":"invoices","dimensions":[],
                "measures":[{"operation":"count","column":null,"alias":"quantity"}],"filters":[],"order_by":[]}}]
        })).unwrap();
        finish(
            &pool,
            &dev,
            Step::Complete(json!({"artifact":implementation,"tests":[]})),
        )
        .await
        .unwrap();
        let qa = opened(&pool, "qa", "qa-a", generated_id).await;
        finish(
            &pool,
            &qa,
            Step::Complete(json!({"patch_hash":implementation["sha256"]})),
        )
        .await
        .unwrap();
        assert_eq!(
            status(&request_task(&pool, &actor.0, generated_id).await.unwrap()),
            "PR_OPEN"
        );
        let ci = opened(&pool, "ci", "ci-a", generated_id).await;
        finish(
            &pool,
            &ci,
            Step::Republish(json!({"details":{"previous_pr":7}})),
        )
        .await
        .unwrap();
        let ci = opened(&pool, "ci", "ci-a", generated_id).await;
        assert!(ci.task["branch"].as_str().unwrap().ends_with("-p1"));
        assert_eq!(ci.task["qa_hash"], implementation["sha256"]);
        let head = "2222222222222222222222222222222222222222";
        finish(&pool,&ci,Step::Complete(json!({"head_sha":head,"base_sha":"1111111111111111111111111111111111111111","pr_number":8}))).await.unwrap();
        assert_eq!(
            status(&request_task(&pool, &actor.0, generated_id).await.unwrap()),
            "MERGE_READY"
        );
        let admin = test_actor(&pool, "ti").await;
        sqlx::query("UPDATE users SET role='admin' WHERE id=$1")
            .bind(admin.id)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO task_approvals(task_id,revision,qa_hash,head_sha,actor_id,reason) VALUES($1,1,$2,$3,$4,'Contrato de integração')")
            .bind(generated_id).bind(implementation["sha256"].as_str()).bind(head).bind(admin.id).execute(&pool).await.unwrap();
        let merge = opened(&pool, "merge", "merge-a", generated_id).await;
        finish(
            &pool,
            &merge,
            Step::Complete(json!({"merged_sha":"3333333333333333333333333333333333333333"})),
        )
        .await
        .unwrap();
        assert_eq!(
            status(&request_task(&pool, &actor.0, generated_id).await.unwrap()),
            "DONE"
        );

        let admin = Actor {
            is_admin: true,
            ..admin
        };
        let fixed = request_fix(
            &pool,
            &actor.0,
            &generated_id.to_string(),
            "Somar só emitidas",
        )
        .await
        .unwrap();
        assert_eq!(status(&fixed), "CHANGES_REQUESTED");
        let published: Value =
            sqlx::query_scalar("SELECT published_artifact FROM tasks WHERE id=$1")
                .bind(generated_id)
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(published, implementation);
        assert!(
            !fixed
                .as_object()
                .unwrap()
                .contains_key("published_artifact")
        );
        assert_eq!(
            request_fix(
                &pool,
                &hr,
                &generated_id.to_string(),
                "Não pode alterar Comercial"
            )
            .await
            .unwrap_err()
            .0,
            StatusCode::FORBIDDEN
        );
        let fixing = opened(&pool, "dev", "dev-a", generated_id).await;
        assert_eq!(
            fixing.task["feedback"]["details"]["comment"],
            "Somar só emitidas"
        );
        let dispatch_task = |action, worker_id| {
            dispatch(
                Extension(pool.clone()),
                Extension(admin.clone()),
                Path(generated_id),
                Json(DispatchInput {
                    action,
                    worker_id,
                    reason: "Ajuste de atribuição".into(),
                }),
            )
        };
        let held = dispatch_task(DispatchAction::Remove, None).await.unwrap().0;
        assert_eq!(held["dispatch_held"], true);
        assert!(!renew(&pool, &fixing).await.unwrap());
        finish(&pool, &fixing, Step::Blocked("Resultado obsoleto"))
            .await
            .unwrap();
        assert!(claim(&pool, "dev", "dev-other").await.unwrap().is_none());
        let assignment = dispatch_task(DispatchAction::Assign, Some("dev-a".into()))
            .await
            .unwrap()
            .0;
        assert_eq!(assignment["dispatch_worker"], "dev-a");
        assert!(claim(&pool, "dev", "dev-other").await.unwrap().is_none());
        let reassigned = opened(&pool, "dev", "dev-a", generated_id).await;
        assert!(reassigned.fence > fixing.fence);
        finish(
            &pool,
            &reassigned,
            Step::Complete(json!({"artifact":implementation,"tests":[]})),
        )
        .await
        .unwrap();
        let qa = opened(&pool, "qa", "qa-a", generated_id).await;
        finish(
            &pool,
            &qa,
            Step::Complete(json!({"patch_hash":implementation["sha256"]})),
        )
        .await
        .unwrap();
        let ci = opened(&pool, "ci", "ci-a", generated_id).await;
        finish(
            &pool,
            &ci,
            Step::rework("CI falhou", json!({"check":"verify"})),
        )
        .await
        .unwrap();
        let correction = request_task(&pool, &actor.0, generated_id).await.unwrap();
        assert_eq!(status(&correction), "CHANGES_REQUESTED");
        let fixing = opened(&pool, "dev", "dev-a", generated_id).await;
        assert_eq!(fixing.task["feedback"]["details"]["check"], "verify");

        let area_limit_micros = i64::from(env_money("MAX_AREA_DAILY_COST_USD", 300)) * 10_000;
        sqlx::query("INSERT INTO llm_usage(id,profile,area,model,reserved_micros) VALUES($1,'chat','comercial','budget-test',$2)")
            .bind(Uuid::new_v4()).bind(area_limit_micros).execute(&pool).await.unwrap();
        let mut tx = pool.begin().await.unwrap();
        assert!(!reserve(&mut tx, first, 1, "dev", 999, &task).await.unwrap());
        tx.rollback().await.unwrap();
    }

    #[test]
    fn monetary_limits_use_decimal_cents() {
        assert_eq!(money("3.00"), Some(300));
        assert_eq!(money("0.5"), Some(50));
        assert_eq!(money("10"), Some(1000));
        assert_eq!(money("3.001"), None);
        assert_eq!(money("-0.50"), None);
        assert_eq!(money("99999999999.00"), None);
    }

    #[test]
    fn artifact_identity_covers_fixed_content_and_path() {
        let artifact = canonical_artifact("invoice_dashboard", false).unwrap();
        assert!(valid_artifact("invoice_dashboard", &artifact));
        assert!(!valid_artifact("purchase_export", &artifact));
        assert!(!valid_artifact(
            "invoice_dashboard",
            &canonical_artifact("invoice_dashboard", true).unwrap()
        ));
        for path in [
            "../.env",
            "portal/src/modules/comercial/../rh/agent-feature.json",
            ".github/workflows/ci.yml",
            "portal/src/modules/comercial/wrapper.tsx",
        ] {
            let mut modified = artifact.clone();
            modified["path"] = json!(path);
            assert!(!valid_artifact("invoice_dashboard", &modified));
        }
        let mut modified = artifact;
        modified["content"] =
            json!("{\"schema_version\":1,\"kind\":\"invoice_dashboard\",\"refresh_seconds\":5}\n");
        assert!(!valid_artifact("invoice_dashboard", &modified));
    }
}
