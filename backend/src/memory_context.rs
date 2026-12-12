use crate::{ApiResult, App, auth::Session, bad, config, forbidden, knowledge, llm, missing};
use axum::{
    Extension, Json, Router,
    extract::{Path, Query, State},
    routing::{get, patch},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::{PgPool, Postgres, Transaction};
use std::time::Duration;
use uuid::Uuid;

pub const RECENT_MESSAGES: i64 = 24;
pub const RECENT_BYTES: usize = 24 * 1024;
const KEEP_RECENT: i64 = 8;

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Summary {
    pub objective: String,
    pub decisions: Vec<Note>,
    pub open_items: Vec<Note>,
    pub details: Vec<Note>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Note {
    pub text: String,
    pub message_id: i64,
}

#[derive(Serialize, sqlx::FromRow)]
pub struct Turn {
    pub id: i64,
    pub role: String,
    pub text: String,
}

fn safe_excerpt(text: &str) -> bool {
    let lower = text.to_lowercase();
    ![
        "senha:",
        "senha é",
        "token:",
        "token é",
        "sk-",
        "ghp_",
        "github_pat_",
        "bearer ",
        "private key",
        "cpf:",
        "cnpj:",
    ]
    .iter()
    .any(|marker| lower.contains(marker))
}

#[derive(Default)]
pub struct Retrieved {
    pub evidence: Vec<Value>,
    pub context: Vec<Value>,
}

pub fn routes() -> Router<App> {
    Router::new()
        .route("/api/chat/projects", get(projects).post(create_project))
        .route(
            "/api/chat/conversations/{id}/project",
            patch(assign_project),
        )
        .route(
            "/api/memory/preferences",
            get(preferences).patch(change_preferences),
        )
}

#[derive(Deserialize)]
struct AreaQuery {
    area: String,
}

pub async fn list_projects(
    pool: &PgPool,
    user: Uuid,
    area: &str,
) -> Result<Vec<Value>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT jsonb_build_object('id',id,'title',title) FROM chat_projects
        WHERE user_id=$1 AND area=$2 ORDER BY title LIMIT 100",
    )
    .bind(user)
    .bind(area)
    .fetch_all(pool)
    .await
}

async fn projects(
    State(app): State<App>,
    Extension(session): Extension<Session>,
    Query(input): Query<AreaQuery>,
) -> ApiResult<Json<Value>> {
    session.user.area(&input.area)?;
    Ok(Json(
        json!({"projects":list_projects(&app.db,session.user.id,&input.area).await?}),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProjectInput {
    area: String,
    title: String,
}

async fn create_project(
    State(app): State<App>,
    Extension(session): Extension<Session>,
    Json(input): Json<ProjectInput>,
) -> ApiResult<Json<Value>> {
    session.user.area(&input.area)?;
    let title = input.title.trim();
    if !(2..=80).contains(&title.chars().count()) || title.chars().any(char::is_control) {
        return Err(bad("Use de 2 a 80 caracteres no nome do projeto."));
    }
    let project: Value = sqlx::query_scalar(
        "INSERT INTO chat_projects(id,user_id,area,title) VALUES($1,$2,$3,$4)
        ON CONFLICT (user_id,area,lower(title)) DO UPDATE SET title=chat_projects.title
        RETURNING jsonb_build_object('id',id,'title',title)",
    )
    .bind(Uuid::new_v4())
    .bind(session.user.id)
    .bind(&input.area)
    .bind(title)
    .fetch_one(&app.db)
    .await?;
    Ok(Json(project))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProjectAssignment {
    area: String,
    project_id: Option<Uuid>,
}

pub async fn check_project(pool: &PgPool, user: Uuid, area: &str, project: Uuid) -> ApiResult<()> {
    let allowed: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM chat_projects WHERE id=$1 AND user_id=$2 AND area=$3)",
    )
    .bind(project)
    .bind(user)
    .bind(area)
    .fetch_one(pool)
    .await?;
    if !allowed {
        return Err(forbidden());
    }
    Ok(())
}

async fn assign_project(
    State(app): State<App>,
    Extension(session): Extension<Session>,
    Path(id): Path<Uuid>,
    Json(input): Json<ProjectAssignment>,
) -> ApiResult<Json<Value>> {
    session.user.area(&input.area)?;
    if let Some(project) = input.project_id {
        check_project(&app.db, session.user.id, &input.area, project).await?;
    }
    let changed = sqlx::query(
        "UPDATE conversations SET project_id=$1 WHERE id=$2 AND user_id=$3 AND area=$4",
    )
    .bind(input.project_id)
    .bind(id)
    .bind(session.user.id)
    .bind(&input.area)
    .execute(&app.db)
    .await?
    .rows_affected();
    if changed == 0 {
        return Err(missing());
    }
    Ok(Json(json!({"project_id":input.project_id})))
}

pub async fn enabled(pool: &PgPool, user: Uuid) -> Result<bool, sqlx::Error> {
    Ok(
        sqlx::query_scalar("SELECT enabled FROM chat_memory_preferences WHERE user_id=$1")
            .bind(user)
            .fetch_optional(pool)
            .await?
            .unwrap_or(true),
    )
}

async fn preferences(
    State(app): State<App>,
    Extension(session): Extension<Session>,
) -> ApiResult<Json<Value>> {
    Ok(Json(
        json!({"enabled":enabled(&app.db,session.user.id).await?}),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PreferenceSetting {
    enabled: bool,
}

async fn change_preferences(
    State(app): State<App>,
    Extension(session): Extension<Session>,
    Json(input): Json<PreferenceSetting>,
) -> ApiResult<Json<Value>> {
    sqlx::query(
        "INSERT INTO chat_memory_preferences(user_id,enabled) VALUES($1,$2)
        ON CONFLICT (user_id) DO UPDATE SET enabled=EXCLUDED.enabled",
    )
    .bind(session.user.id)
    .bind(input.enabled)
    .execute(&app.db)
    .await?;
    Ok(Json(json!({"enabled":input.enabled})))
}

pub fn clipped(text: &str, bytes: usize) -> &str {
    &text[..text.floor_char_boundary(bytes.min(text.len()))]
}

pub async fn retrieve(
    pool: &PgPool,
    user: Uuid,
    area: &str,
    conversation: Uuid,
    query: &str,
) -> ApiResult<Retrieved> {
    let mut result = Retrieved::default();
    let checkpoint: Option<Value> = sqlx::query_scalar(
        "SELECT p.summary FROM chat_checkpoints p JOIN conversations c ON c.id=p.conversation_id
        WHERE c.id=$1 AND c.user_id=$2 AND c.area=$3",
    )
    .bind(conversation)
    .bind(user)
    .bind(area)
    .fetch_optional(pool)
    .await?;
    if let Some(summary) = checkpoint {
        result
            .evidence
            .push(json!({"kind":"chat","id":conversation,"title":"Resumo deste chat","area":area}));
        result
            .context
            .push(json!({"kind":"chat_summary","summary":summary}));
    }
    if !enabled(pool, user).await? {
        return Ok(result);
    }
    let preferences: Vec<(Uuid,String)> = sqlx::query_as(
        "SELECT id,body FROM memory_entries WHERE status='approved'
        AND (expires_at IS NULL OR expires_at>now()) AND
        ((user_id=$1 AND area=$2 AND scope='individual') OR (area=$2 AND scope='setorial') OR scope='corporativo')
        ORDER BY (tsvector_to_array(to_tsvector('portuguese',body)) && tsvector_to_array(to_tsvector('portuguese',$3))) DESC,
        (scope='individual') DESC, updated_at DESC LIMIT 5"
    ).bind(user).bind(area).bind(clipped(query,1200)).fetch_all(pool).await?;
    for (id, body) in preferences {
        result
            .evidence
            .push(json!({"kind":"memory","id":id,"title":"Preferência confirmada","area":area}));
        result.context.push(json!({"kind":"memory","body":body}));
    }

    let project: Option<Uuid> = sqlx::query_scalar(
        "SELECT project_id FROM conversations WHERE id=$1 AND user_id=$2 AND area=$3",
    )
    .bind(conversation)
    .bind(user)
    .bind(area)
    .fetch_one(pool)
    .await?;
    let project = if project.is_some() {
        project
    } else {
        let matches: Vec<Uuid> = sqlx::query_scalar(
            "SELECT id FROM chat_projects WHERE user_id=$1 AND area=$2 AND
             position(' ' || lower(title) || ' ' IN ' ' || regexp_replace(lower($3),'[[:punct:][:space:]]+',' ','g') || ' ')>0 LIMIT 2"
        ).bind(user).bind(area).bind(clipped(query,1200)).fetch_all(pool).await?;
        if matches.len() == 1 {
            Some(matches[0])
        } else {
            None
        }
    };
    if let Some(project) = project {
        let conversations: Vec<(Uuid,String,Option<Value>)> = sqlx::query_as(
            "SELECT c.id,c.title,s.summary FROM conversations c LEFT JOIN chat_checkpoints s ON s.conversation_id=c.id
             WHERE c.project_id=$1 AND c.user_id=$2 AND c.area=$3 AND c.id<>$4 AND EXISTS (SELECT 1 FROM messages m WHERE m.conversation_id=c.id)
             ORDER BY (tsvector_to_array(to_tsvector('portuguese',c.title || ' ' || COALESCE(s.summary->>'objective','')))
                       && tsvector_to_array(to_tsvector('portuguese',$5))) DESC,c.touched_at DESC LIMIT 3"
        ).bind(project).bind(user).bind(area).bind(conversation).bind(clipped(query,1200)).fetch_all(pool).await?;
        for (id, title, summary) in conversations {
            let original: Vec<String> = sqlx::query_scalar(
                "SELECT text FROM ((SELECT id,text FROM messages WHERE conversation_id=$1 AND role='user' ORDER BY id DESC LIMIT 3)
                   UNION (SELECT id,text FROM messages WHERE conversation_id=$1 AND role='user' ORDER BY id LIMIT 1)) original ORDER BY id DESC"
            ).bind(id).fetch_all(pool).await?;
            let draft: Option<Value> = sqlx::query_scalar(
                "SELECT metadata#>'{draft,spec}' FROM messages WHERE conversation_id=$1
                AND metadata#>>'{draft,spec,review_only}'='true' ORDER BY id DESC LIMIT 1",
            )
            .bind(id)
            .fetch_optional(pool)
            .await?;
            let draft: Option<Value> = draft.map(|spec| json!({"title":spec["title"],"scope":spec["scope"],"dependencies":spec["dependencies"]}));
            let passages: Vec<_> = original
                .iter()
                .rev()
                .filter(|line| safe_excerpt(line))
                .map(|line| {
                    if preference_phrase(line).is_some() {
                        line.split_inclusive(['.', '!', '?', '\n'])
                            .map(str::trim)
                            .filter(|part| preference_phrase(part).is_none())
                            .collect::<Vec<_>>()
                            .join(" ")
                    } else {
                        line.clone()
                    }
                })
                .filter(|line| !line.is_empty())
                .map(|line| clipped(&line, 320).to_owned())
                .collect();
            let compact = summary.as_ref().map(|summary|json!({
                "objective":summary["objective"],
                "decisions":summary["decisions"].as_array().into_iter().flatten().take(3).collect::<Vec<_>>(),
                "open_items":summary["open_items"].as_array().into_iter().flatten().take(2).collect::<Vec<_>>(),
            }));
            let draft = draft.as_ref().map(|value|json!({
                "title":value["title"],
                "scope":value["scope"].as_array().into_iter().flatten().filter_map(Value::as_str).take(6).filter(|item|safe_excerpt(item)).map(|item|clipped(item,180)).collect::<Vec<_>>(),
                "dependencies":value["dependencies"].as_array().into_iter().flatten().filter_map(Value::as_str).take(2).filter(|item|safe_excerpt(item)).map(|item|clipped(item,150)).collect::<Vec<_>>(),
            }));
            result.context.push(json!({"kind":"project_chat","title":title,"checkpoint":compact,"draft":draft,"user_messages":passages}));
            result
                .evidence
                .push(json!({"kind":"project_chat","id":id,"title":title,"area":area}));
        }
    }
    Ok(result)
}

pub fn preference_key(body: &str) -> String {
    let normalized = body
        .to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    format!(
        "{:x}",
        Sha256::digest(normalized.trim_end_matches(['.', '!', '?']).as_bytes())
    )
}

fn preference_phrase(text: &str) -> Option<(&str, bool)> {
    let text = text.trim();
    let explicit = text
        .split_inclusive(['.', '!', '?', '\n'])
        .find_map(|sentence| {
            let sentence = sentence.trim();
            let lower = sentence.to_lowercase();
            ["lembre que ", "lembre-se que "]
                .into_iter()
                .find_map(|prefix| lower.starts_with(prefix).then(|| &sentence[prefix.len()..]))
        });
    let lower = text.to_lowercase();
    let body = if let Some(sent) = explicit {
        sent.trim()
    } else if lower.starts_with("prefiro ") || lower.starts_with("costumo ") {
        text
    } else {
        return None;
    };
    let body_lower = body.to_lowercase();
    if !(6..=260).contains(&body.chars().count())
        || body.contains('\n')
        || [
            "senha",
            "token",
            "segredo",
            "credencial",
            "cpf",
            "cnpj",
            "sk-",
            "ghp_",
            "cartão",
            "chave privada",
        ]
        .iter()
        .any(|value| body_lower.contains(value))
    {
        return None;
    }
    Some((body, explicit.is_some()))
}

#[cfg(test)]
mod preference_tests {
    use super::preference_phrase;

    #[test]
    fn recognizes_explicit_memory_in_a_turn_that_also_confirms_a_decision() {
        assert_eq!(
            preference_phrase(
                "Decidimos usar barras. Lembre que prefiro Excel com o período no cabeçalho."
            ),
            Some(("prefiro Excel com o período no cabeçalho.", true))
        );
        assert!(
            preference_phrase("Decidimos usar barras. Lembre que minha senha é secreta.").is_none()
        );
        assert!(preference_phrase("Combinamos que prefiro uma pizza no gráfico.").is_none());
    }
}

pub async fn learn(
    pool: &PgPool,
    user: Uuid,
    area: &str,
    conversation: Uuid,
    text: &str,
) -> ApiResult<Option<Value>> {
    let Some((body, explicit)) = preference_phrase(text) else {
        return Ok(None);
    };
    if !enabled(pool, user).await? {
        return Ok(None);
    }
    let key = preference_key(body);
    if !explicit {
        let forgotten: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM forgotten_chat_preferences WHERE user_id=$1 AND area=$2 AND preference_key=$3)")
            .bind(user).bind(area).bind(&key).fetch_one(pool).await?;
        if forgotten {
            return Ok(None);
        }
        sqlx::query(
            "INSERT INTO chat_preference_signals(conversation_id,preference_key) VALUES($1,$2)
            ON CONFLICT (conversation_id,preference_key) DO UPDATE SET created_at=now()",
        )
        .bind(conversation)
        .bind(&key)
        .execute(pool)
        .await?;
        let repeated: i64 = sqlx::query_scalar("SELECT count(*) FROM chat_preference_signals s JOIN conversations c ON c.id=s.conversation_id
            WHERE c.user_id=$1 AND c.area=$2 AND s.preference_key=$3 AND s.created_at>=now()-interval '90 days'")
            .bind(user).bind(area).bind(&key).fetch_one(pool).await?;
        if repeated < 2 {
            return Ok(None);
        }
    }
    let candidate = knowledge::candidate(pool, user, area, body, Some(conversation)).await?;
    Ok((candidate["status"] == "pending").then_some(candidate))
}

pub async fn schedule(tx: &mut Transaction<'_, Postgres>, id: Uuid) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO chat_compaction_queue(conversation_id)
        SELECT $1 FROM (SELECT octet_length(m.text) AS size FROM messages m WHERE m.conversation_id=$1
        AND m.id>COALESCE((SELECT through_id FROM chat_checkpoints WHERE conversation_id=$1),0)
        ORDER BY m.id DESC LIMIT 64) AS recent
        HAVING count(*)>$2 OR (count(*)>$3 AND sum(size)>$4)
        ON CONFLICT DO NOTHING"
    ).bind(id).bind(RECENT_MESSAGES).bind(KEEP_RECENT).bind(RECENT_BYTES as i64).execute(&mut **tx).await?;
    Ok(())
}

pub fn summary_schema() -> Value {
    let notes = json!({"type":"array","items":{"type":"object","additionalProperties":false,
        "required":["text","message_id"],"properties":{"text":{"type":"string"},"message_id":{"type":"integer"}}}});
    json!({"type":"object","additionalProperties":false,"required":["objective","decisions","open_items","details"],
        "properties":{"objective":{"type":"string"},"decisions":notes,"open_items":notes,"details":notes}})
}

fn sanitize_summary(mut summary: Summary, previous: &Summary, turns: &[Turn]) -> Summary {
    let user_sources = |id| {
        turns
            .iter()
            .any(|turn| turn.id == id && turn.role == "user")
    };
    let any_source = |id| turns.iter().any(|turn| turn.id == id);
    let allowed = |id, prior: &[Note]| prior.iter().any(|note| note.message_id == id);
    let trim = |list: &mut Vec<Note>, allowed_source: &dyn Fn(i64) -> bool| {
        list.retain(|note| {
            !note.text.trim().is_empty()
                && safe_excerpt(&note.text)
                && allowed_source(note.message_id)
        });
        list.truncate(6);
        for note in list {
            note.text = clipped(note.text.trim(), 260).into();
        }
    };
    summary.objective = if safe_excerpt(&summary.objective) {
        clipped(summary.objective.trim(), 250).into()
    } else {
        String::new()
    };
    trim(&mut summary.decisions, &|id| {
        user_sources(id) || allowed(id, &previous.decisions)
    });
    trim(&mut summary.open_items, &|id| {
        any_source(id) || allowed(id, &previous.open_items)
    });
    trim(&mut summary.details, &|id| {
        any_source(id) || allowed(id, &previous.details)
    });
    summary
}

fn fallback_summary(previous: Summary, turns: &[Turn]) -> Summary {
    let mut summary = previous;
    for turn in turns.iter().filter(|turn| {
        turn.role == "user" && safe_excerpt(&turn.text) && preference_phrase(&turn.text).is_none()
    }) {
        if summary.objective.is_empty() {
            summary.objective = clipped(&turn.text, 250).to_owned();
        }
        let line = Note {
            text: clipped(&turn.text, 260).into(),
            message_id: turn.id,
        };
        if turn.text.trim_end().ends_with('?') {
            summary.open_items.push(line);
            if summary.open_items.len() > 6 {
                summary.open_items.remove(0);
            }
        } else if [
            "decid",
            "mant",
            "confirmado",
            "fica no escopo",
            "vamos usar",
        ]
        .iter()
        .any(|marker| turn.text.to_lowercase().contains(marker))
        {
            summary.decisions.push(line);
            if summary.decisions.len() > 6 {
                summary.decisions.remove(0);
            }
        } else {
            summary.details.push(line);
            if summary.details.len() > 6 {
                summary.details.remove(0);
            }
        }
    }
    summary
}

#[derive(sqlx::FromRow)]
struct Work {
    conversation_id: Uuid,
    attempts: i32,
}

async fn compact_one(app: &App) -> ApiResult<bool> {
    let lease = Uuid::new_v4();
    let work: Option<Work> = sqlx::query_as(
        "WITH next AS (SELECT conversation_id FROM chat_compaction_queue WHERE available_at<=now()
          AND (lease_until IS NULL OR lease_until<=now()) ORDER BY available_at
          FOR UPDATE SKIP LOCKED LIMIT 1)
         UPDATE chat_compaction_queue q SET lease=$1,lease_until=now()+interval '3 minutes',attempts=attempts+1
         FROM next WHERE q.conversation_id=next.conversation_id RETURNING q.conversation_id,q.attempts"
    ).bind(lease).fetch_optional(&app.db).await?;
    let Some(work) = work else {
        return Ok(false);
    };
    let id = work.conversation_id;
    let result = compact_claimed(app, id, lease).await;
    if let Err(error) = result {
        if work.attempts >= 3 {
            sqlx::query("DELETE FROM chat_compaction_queue WHERE conversation_id=$1 AND lease=$2")
                .bind(id)
                .bind(lease)
                .execute(&app.db)
                .await?;
        } else {
            sqlx::query("UPDATE chat_compaction_queue SET lease=NULL,lease_until=NULL,available_at=now()+interval '5 minutes' WHERE conversation_id=$1 AND lease=$2")
                .bind(id).bind(lease).execute(&app.db).await?;
        }
        return Err(error);
    }
    Ok(true)
}

async fn compact_claimed(app: &App, id: Uuid, lease: Uuid) -> ApiResult<()> {
    let (area,through,previous): (String,i64,Option<Value>) = sqlx::query_as(
        "SELECT c.area,COALESCE(s.through_id,0),s.summary FROM conversations c LEFT JOIN chat_checkpoints s ON s.conversation_id=c.id WHERE c.id=$1"
    ).bind(id).fetch_optional(&app.db).await?.ok_or_else(missing)?;
    let previous: Summary = previous
        .and_then(|value| serde_json::from_value(value).ok())
        .unwrap_or_default();
    let mut turns: Vec<Turn> = sqlx::query_as(
        "SELECT id,role,text FROM messages WHERE conversation_id=$1 AND id>$2 AND
        id<(SELECT id FROM messages WHERE conversation_id=$1 ORDER BY id DESC OFFSET $3 LIMIT 1)
        ORDER BY id LIMIT 32",
    )
    .bind(id)
    .bind(through)
    .bind(KEEP_RECENT - 1)
    .fetch_all(&app.db)
    .await?;
    let mut budget: usize = 24 * 1024;
    turns.retain_mut(|turn| {
        if !safe_excerpt(&turn.text) {
            turn.text = "[Trecho sensível omitido]".into();
        }
        let size = turn.text.len().min(10 * 1024) + 40;
        let Some(next) = budget.checked_sub(size) else {
            budget = 0;
            return false;
        };
        budget = next;
        turn.text.truncate(
            turn.text
                .floor_char_boundary(turn.text.len().min(10 * 1024)),
        );
        true
    });
    let updated = if let Some(last) = turns.last() {
        let summary = if app.llm_mode == "real" && config("CHAT_COMPACTION_LLM", "true") == "true" {
            match llm::compact_chat(app, &area, &previous, &turns).await {
                Ok(summary) => sanitize_summary(summary, &previous, &turns),
                Err(error) => {
                    tracing::warn!(status = error.0.as_u16(), "Compactação usando resumo local");
                    fallback_summary(previous, &turns)
                }
            }
        } else {
            fallback_summary(previous, &turns)
        };
        Some((last.id, json!(summary)))
    } else {
        None
    };
    let mut tx = app.db.begin().await?;
    let lease_matched =
        sqlx::query("DELETE FROM chat_compaction_queue WHERE conversation_id=$1 AND lease=$2")
            .bind(id)
            .bind(lease)
            .execute(&mut *tx)
            .await?
            .rows_affected()
            == 1;
    if lease_matched && let Some((marker, summary)) = updated {
        sqlx::query("INSERT INTO chat_checkpoints(conversation_id,through_id,summary) VALUES($1,$2,$3)
            ON CONFLICT (conversation_id) DO UPDATE SET through_id=EXCLUDED.through_id,summary=EXCLUDED.summary,updated_at=now()
            WHERE chat_checkpoints.through_id<EXCLUDED.through_id")
            .bind(id).bind(marker).bind(summary).execute(&mut *tx).await?;
        schedule(&mut tx, id).await?;
    }
    tx.commit().await?;
    Ok(())
}

pub async fn compact_loop(app: App) {
    let mut housekeeping = tokio::time::interval(Duration::from_secs(3600));
    loop {
        tokio::select! {
            _ = housekeeping.tick() => {
                if sqlx::query("DELETE FROM chat_preference_signals WHERE created_at<now()-interval '90 days'")
                    .execute(&app.db).await.is_err() {
                    tracing::warn!("Limpeza dos sinais de preferência adiada");
                }
            }
            _ = tokio::time::sleep(Duration::from_secs(8)) => {
                if let Err(error) = compact_one(&app).await {
                    tracing::warn!(status=error.0.as_u16(),"Compactação de conversa adiada");
                }
            }
        }
    }
}
