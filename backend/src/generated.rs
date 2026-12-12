use crate::{ApiError, ApiResult, auth::Session, bad, forbidden, mirror, missing};
use axum::{
    Extension, Json, Router,
    extract::{Path, Query},
    http::StatusCode,
    routing::get,
};
use chrono::{NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use std::{
    collections::{BTreeMap, HashSet},
    fs,
    path::Path as FsPath,
    sync::OnceLock,
};
use uuid::Uuid;

pub const KIND: &str = "generated_app";

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Application {
    title: String,
    default_days: Option<i64>,
    refresh_seconds: u32,
    widgets: Vec<Widget>,
    datasets: Vec<Dataset>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Dataset {
    id: String,
    query: mirror::Query,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Widget {
    kind: WidgetKind,
    title: String,
    dataset: String,
    category: String,
    value: String,
    format: Format,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
enum WidgetKind {
    Metric,
    Bar,
    Pie,
    Table,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BuildChecks {
    required_widgets: Vec<WidgetKind>,
    default_days: Option<i64>,
    refresh_seconds: Option<u32>,
}

impl BuildChecks {
    pub fn is_valid(&self) -> bool {
        self.required_widgets.len() <= 8
            && self
                .default_days
                .is_none_or(|days| (1..=90).contains(&days))
            && self
                .refresh_seconds
                .is_none_or(|refresh| refresh == 0 || (15..=300).contains(&refresh))
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Format {
    Number,
    Brl,
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Source {
    schema_version: u32,
    task_id: Uuid,
    area: String,
    app: Application,
    sql: Vec<String>,
}

fn object(fields: &[(&str, Value)]) -> Value {
    let properties: Map<_, _> = fields
        .iter()
        .map(|(key, value)| ((*key).into(), value.clone()))
        .collect();
    json!({"type":"object", "additionalProperties":false, "properties":properties,
        "required":fields.iter().map(|(key,_)| key).collect::<Vec<_>>()})
}

pub fn output_schema() -> Value {
    let text = || json!({"type":"string"});
    let choices = |values: &[&str]| json!({"type":"string","enum":values});
    let list = |item| json!({"type":"array","items":item});
    let query = object(&[
        ("table", text()),
        (
            "dimensions",
            list(object(&[
                ("column", text()),
                ("alias", text()),
                ("grain", choices(&["none", "day", "month"])),
            ])),
        ),
        (
            "measures",
            list(object(&[
                ("operation", choices(&["count", "sum", "avg", "min", "max"])),
                ("column", json!({"type":["string","null"]})),
                ("alias", text()),
            ])),
        ),
        (
            "filters",
            list(object(&[
                ("column", text()),
                ("operator", choices(&["eq", "ne"])),
                ("value", text()),
            ])),
        ),
        (
            "order_by",
            list(object(&[
                ("alias", text()),
                ("direction", choices(&["asc", "desc"])),
            ])),
        ),
    ]);
    let widget = object(&[
        ("kind", choices(&["metric", "bar", "pie", "table"])),
        ("title", text()),
        ("dataset", text()),
        ("category", text()),
        ("value", text()),
        ("format", choices(&["number", "brl"])),
    ]);
    let manifest = object(&[
        ("title", text()),
        ("default_days", json!({"type":["integer","null"]})),
        ("refresh_seconds", json!({"type":"integer"})),
        ("widgets", list(widget)),
        (
            "datasets",
            list(object(&[("id", text()), ("query", query)])),
        ),
    ]);
    object(&[
        ("outcome", choices(&["success", "blocked"])),
        ("summary", text()),
        ("app", json!({"anyOf":[manifest,{"type":"null"}]})),
    ])
}

fn label(value: &str) -> bool {
    !value.trim().is_empty() && value.len() <= 160 && !value.chars().any(char::is_control)
}

impl Application {
    fn check_requirements(&self, task: &Value) -> Result<(), &'static str> {
        let value = &task["spec"]["build_checks"];
        if value.is_null() {
            return Ok(());
        }
        let checks: BuildChecks = serde_json::from_value(value.clone())
            .map_err(|_| "Os critérios automáticos da proposta são inválidos")?;
        if checks
            .default_days
            .is_some_and(|days| self.default_days != Some(days))
            || checks
                .refresh_seconds
                .is_some_and(|refresh| self.refresh_seconds != refresh)
        {
            return Err("O período ou a atualização diverge da proposta aprovada");
        }
        for kind in &checks.required_widgets {
            let expected = checks
                .required_widgets
                .iter()
                .filter(|item| *item == kind)
                .count();
            if self
                .widgets
                .iter()
                .filter(|widget| &widget.kind == kind)
                .count()
                < expected
            {
                return Err("O layout não contém todos os componentes da proposta aprovada");
            }
        }
        Ok(())
    }
    fn validate(&self, area: &str) -> Result<Vec<String>, &'static str> {
        if !label(&self.title)
            || self
                .default_days
                .is_some_and(|days| !(1..=90).contains(&days))
            || !(self.refresh_seconds == 0 || (15..=300).contains(&self.refresh_seconds))
            || !(1..=8).contains(&self.widgets.len())
            || !(1..=6).contains(&self.datasets.len())
        {
            return Err("A definição contém título, período, atualização ou layout inválido");
        }
        let mut ids = HashSet::new();
        let mut statements = Vec::new();
        for dataset in &self.datasets {
            if dataset.id.is_empty()
                || dataset.id.len() > 32
                || !dataset
                    .id
                    .bytes()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_')
                || !ids.insert(&dataset.id)
            {
                return Err("Identificador de dataset inválido ou repetido");
            }
            if !self
                .widgets
                .iter()
                .any(|widget| widget.dataset == dataset.id)
            {
                return Err("Dataset sem uso no layout");
            }
            statements.push(
                mirror::sql(area, &dataset.query)
                    .map_err(|_| "Consulta fora do esquema permitido ou inválida")?,
            );
        }
        for widget in &self.widgets {
            let dataset = self
                .datasets
                .iter()
                .find(|dataset| dataset.id == widget.dataset)
                .ok_or("O widget referencia um dataset inexistente")?;
            let columns = mirror::columns(&dataset.query);
            let category = matches!(widget.kind, WidgetKind::Bar | WidgetKind::Pie);
            if !label(&widget.title)
                || (widget.kind != WidgetKind::Table && !columns.contains(&widget.value.as_str()))
                || (category
                    && (!columns.contains(&widget.category.as_str())
                        || widget.category == widget.value))
            {
                return Err("O widget referencia colunas inválidas ou sem título");
            }
        }
        Ok(statements)
    }

    async fn data(
        &self,
        pool: &PgPool,
        area: &str,
        filters: &Filters,
    ) -> Result<Value, &'static str> {
        let mut values = Map::new();
        for dataset in &self.datasets {
            let rows = mirror::run(
                pool,
                area,
                &dataset.query,
                &filters.branch_id,
                filters.date_from,
                filters.date_to,
            )
            .await
            .map_err(|_| "O espelho não conseguiu executar a consulta validada")?;
            values.insert(dataset.id.clone(), json!(rows));
        }
        for widget in &self.widgets {
            if widget.kind == WidgetKind::Table {
                continue;
            }
            let rows = values[&widget.dataset]
                .as_array()
                .ok_or("Dataset inválido")?;
            if widget.kind == WidgetKind::Metric && rows.len() > 1 {
                return Err("Indicadores precisam retornar no máximo uma linha");
            }
            let mut categories = HashSet::new();
            for row in rows {
                let value = &row[&widget.value];
                if !value.is_number() && !value.is_null()
                    || widget.kind == WidgetKind::Pie && value.as_f64().is_some_and(|v| v < 0.0)
                {
                    return Err(
                        "A medida do gráfico precisa ser numérica e a pizza aceita valores positivos",
                    );
                }
                if matches!(widget.kind, WidgetKind::Bar | WidgetKind::Pie) {
                    let category = &row[&widget.category];
                    if category.is_null() || !categories.insert(category.to_string()) {
                        return Err("As categorias do gráfico devem ser únicas e preenchidas");
                    }
                }
            }
        }
        Ok(json!({"datasets":values,"as_of":Utc::now()}))
    }
}

fn path(area: &str, id: Uuid) -> String {
    format!("portal/extensions/{area}/{id}.json")
}

pub fn artifact_path(area: &str, id: Uuid) -> String {
    path(area, id)
}

pub fn artifact(task: &Value, app: Value) -> Result<Value, &'static str> {
    let mut app: Application =
        serde_json::from_value(app).map_err(|_| "O Dev retornou uma definição inválida")?;
    let area = task["area"].as_str().ok_or("Área ausente")?;
    let id: Uuid = serde_json::from_value(task["id"].clone()).map_err(|_| "Tarefa inválida")?;
    let sql = app.validate(area)?;
    let has_date = app
        .datasets
        .iter()
        .any(|set| mirror::has_date(area, &set.query) == Ok(true));
    app.default_days = has_date.then(|| app.default_days.unwrap_or(30));
    app.check_requirements(task)?;
    let source = json!({"schema_version":1,"area":area,"task_id":id,"app":app,"sql":sql});
    let content =
        serde_json::to_string_pretty(&source).map_err(|_| "Falha ao registrar a definição")?;
    Ok(json!({"path":path(area,id),"content":content,
        "sha256":format!("{:x}",Sha256::digest(content.as_bytes()))}))
}

fn verified(artifact: &Value) -> Option<Source> {
    let content = artifact["content"].as_str()?;
    if content.len() > 96_000
        || artifact["sha256"] != format!("{:x}", Sha256::digest(content.as_bytes()))
    {
        return None;
    }
    let source: Source = serde_json::from_str(content).ok()?;
    if source.schema_version != 1
        || artifact["path"] != path(&source.area, source.task_id)
        || source.app.validate(&source.area).ok()? != source.sql
    {
        return None;
    }
    Some(source)
}

fn task_source(task: &Value) -> Option<Source> {
    let source = verified(&task["artifact"])?;
    (task["id"] == source.task_id.to_string() && task["area"] == source.area).then_some(source)
}

pub fn valid_artifact(artifact: &Value) -> bool {
    verified(artifact).is_some()
}

pub fn publishable_path(task: &Value) -> Option<&str> {
    let source = task_source(task)?;
    source.app.check_requirements(task).ok()?;
    let path = task["artifact"]["path"].as_str()?;
    (task["spec"]["allowed_paths"] == json!([path])).then_some(path)
}

fn load_directory(root: &FsPath) -> Result<BTreeMap<Uuid, Source>, String> {
    let mut sources = BTreeMap::new();
    let invalid = |error: std::io::Error| error.to_string();
    for entry in fs::read_dir(root).map_err(invalid)? {
        let entry = entry.map_err(invalid)?;
        let name = entry.file_name();
        if name == "README.md" && entry.file_type().map_err(invalid)?.is_file() {
            continue;
        }
        let Some(area) = name
            .to_str()
            .filter(|name| crate::auth::AREAS.iter().any(|(area, _)| area == name))
        else {
            return Err("Área inválida no diretório de extensões".into());
        };
        if !entry.file_type().map_err(invalid)?.is_dir() {
            return Err("A área de extensões precisa ser um diretório regular".into());
        }
        for file in fs::read_dir(entry.path()).map_err(invalid)? {
            let file = file.map_err(invalid)?;
            let meta = fs::symlink_metadata(file.path()).map_err(invalid)?;
            let name = file.file_name();
            let id = name
                .to_str()
                .and_then(|name| name.strip_suffix(".json"))
                .and_then(|stem| Uuid::parse_str(stem).ok());
            let Some(id) = id.filter(|_| meta.is_file() && meta.len() <= 96_000) else {
                return Err("Arquivo inválido no diretório de extensões".into());
            };
            let content = fs::read_to_string(file.path()).map_err(invalid)?;
            let content_path = format!("portal/extensions/{area}/{}", name.to_string_lossy());
            let hash = format!("{:x}", Sha256::digest(content.as_bytes()));
            let source = verified(&json!({"path":content_path,"content":content,"sha256":hash}))
                .ok_or_else(|| format!("Extensão {id} inválida ou com SQL divergente"))?;
            if sources.insert(id, source).is_some() {
                return Err(format!("Extensão {id} repetida"));
            }
        }
    }
    Ok(sources)
}

fn installed() -> &'static BTreeMap<Uuid, Source> {
    static SOURCES: OnceLock<BTreeMap<Uuid, Source>> = OnceLock::new();
    SOURCES.get_or_init(|| {
        let root = crate::config("GENERATED_EXTENSIONS_DIR", "/app/extensions");
        match load_directory(FsPath::new(&root)) {
            Ok(sources) => sources,
            Err(error) => {
                tracing::warn!(%error,"Falha na leitura das extensões integradas");
                BTreeMap::new()
            }
        }
    })
}

pub async fn verify_directory(root: &FsPath, live_data: bool) -> Result<(), String> {
    let sources = load_directory(root)?;
    if live_data && !sources.is_empty() {
        let pool = mirror::pool().map_err(|error| error.to_string())?;
        let today = Utc::now()
            .with_timezone(&chrono_tz::America::Sao_Paulo)
            .date_naive();
        for (id, source) in &sources {
            let filters = Filters {
                branch_id: "01".into(),
                date_from: today
                    - chrono::Duration::days(source.app.default_days.unwrap_or(30) - 1),
                date_to: today,
            };
            source
                .app
                .data(&pool, &source.area, &filters)
                .await
                .map_err(|error| format!("Extensão {id}: {error}"))?;
        }
    }
    println!("{} extensões verificadas.", sources.len());
    Ok(())
}

pub async fn check(
    task: &Value,
    artifact: &Value,
    branches: &[String],
) -> Result<(), &'static str> {
    let source =
        verified(artifact).ok_or("O código gerado não corresponde ao hash ou ao escopo")?;
    if task["id"] != source.task_id.to_string() || task["area"] != source.area {
        return Err("O código pertence a outra tarefa ou área");
    }
    source.app.check_requirements(task)?;
    let branch = branches
        .first()
        .ok_or("O solicitante não tem filial autorizada")?;
    let today = Utc::now()
        .with_timezone(&chrono_tz::America::Sao_Paulo)
        .date_naive();
    let filters = Filters {
        branch_id: branch.clone(),
        date_from: today - chrono::Duration::days(source.app.default_days.unwrap_or(30) - 1),
        date_to: today,
    };
    let pool = mirror::pool().map_err(|_| "Conexão com o espelho indisponível")?;
    source.app.data(&pool, &source.area, &filters).await?;
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Filters {
    branch_id: String,
    date_from: NaiveDate,
    date_to: NaiveDate,
}

#[derive(Deserialize)]
struct AppList {
    area: String,
}

pub fn routes<S: Clone + Send + Sync + 'static>() -> Router<S> {
    Router::new()
        .route("/api/generated-apps", get(list))
        .route("/api/generated-apps/{id}", get(definition).post(data))
}

const UNAVAILABLE: ApiError = ApiError(
    StatusCode::SERVICE_UNAVAILABLE,
    "Consulta ao espelho indisponível",
);

async fn published(pool: &PgPool, session: &Session, id: Uuid) -> ApiResult<Source> {
    let task: Option<Value> = sqlx::query_scalar(
        "SELECT to_jsonb(t) FROM tasks t WHERE id=$1 AND kind='generated_app' AND status='DONE' AND artifact->>'sha256'=qa_hash",
    ).bind(id).fetch_optional(pool).await?;
    if let Some(task) = task {
        session
            .user
            .area(task["area"].as_str().ok_or_else(missing)?)?;
        return task_source(&task).ok_or_else(missing);
    }
    let source = installed().get(&id).ok_or_else(missing)?;
    session.user.area(&source.area)?;
    Ok(source.clone())
}

async fn list(
    Extension(pool): Extension<PgPool>,
    Extension(session): Extension<Session>,
    Query(filter): Query<AppList>,
) -> ApiResult<Json<Value>> {
    session.user.area(&filter.area)?;
    let mut apps: Vec<Value> = sqlx::query_scalar(
        "SELECT jsonb_build_object('id',id,'title',title) FROM tasks
        WHERE area=$1 AND kind='generated_app' AND status='DONE' AND artifact->>'sha256'=qa_hash
        ORDER BY updated_at DESC LIMIT 100",
    )
    .bind(&filter.area)
    .fetch_all(&pool)
    .await?;
    for (id, source) in installed() {
        if source.area == filter.area && !apps.iter().any(|entry| entry["id"] == id.to_string()) {
            apps.push(json!({"id":id,"title":source.app.title}));
        }
    }
    Ok(Json(json!({"apps":apps})))
}

async fn definition(
    Extension(pool): Extension<PgPool>,
    Extension(session): Extension<Session>,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<Value>> {
    let source = published(&pool, &session, id).await?;
    Ok(Json(json!({"title":source.app.title,"area":source.area,
        "default_days":source.app.default_days,"refresh_seconds":source.app.refresh_seconds,
        "widgets":source.app.widgets})))
}

async fn data(
    Extension(pool): Extension<PgPool>,
    Extension(session): Extension<Session>,
    Path(id): Path<Uuid>,
    Json(filters): Json<Filters>,
) -> ApiResult<Json<Value>> {
    let source = published(&pool, &session, id).await?;
    if !session.user.branches.contains(&filters.branch_id) {
        return Err(forbidden());
    }
    if !(0..90).contains(&(filters.date_to - filters.date_from).num_days()) {
        return Err(bad("Informe um intervalo de 1 a 90 dias."));
    }
    let mirror = mirror::pool().map_err(|_| UNAVAILABLE)?;
    Ok(Json(
        source
            .app
            .data(&mirror, &source.area, &filters)
            .await
            .map_err(|_| UNAVAILABLE)?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_matches_approved_widgets_and_timing() {
        let task = json!({
            "id": Uuid::new_v4(), "area":"comercial",
            "spec":{"build_checks":{"required_widgets":["pie"],"default_days":30,"refresh_seconds":30}}
        });
        let mut app = json!({
            "title":"Notas por status","default_days":30,"refresh_seconds":30,
            "widgets":[{"kind":"pie","title":"Situação","dataset":"notes","category":"status","value":"quantity","format":"number"}],
            "datasets":[{"id":"notes","query":{
                "table":"invoices","dimensions":[{"column":"status","alias":"status","grain":"none"}],
                "measures":[{"operation":"count","column":null,"alias":"quantity"}],"filters":[],"order_by":[]
            }}]
        });
        let code = artifact(&task, app.clone()).unwrap();
        assert!(valid_artifact(&code));
        let mut changed = code.clone();
        changed["content"] = json!("edited");
        assert!(!valid_artifact(&changed));
        app["widgets"][0]["kind"] = json!("bar");
        assert!(artifact(&task, app.clone()).is_err());
        app["widgets"][0]["kind"] = json!("pie");
        app["refresh_seconds"] = json!(60);
        assert!(artifact(&task, app).is_err());
    }

    #[test]
    fn table_without_date_has_no_default_period() {
        let task = json!({"id":Uuid::new_v4(),"area":"comercial","spec":{}});
        let app = json!({
            "title":"Clientes","default_days":30,"refresh_seconds":0,
            "widgets":[{"kind":"table","title":"Clientes","dataset":"customers","category":"","value":"","format":"number"}],
            "datasets":[{"id":"customers","query":{
                "table":"customers","dimensions":[{"column":"name","alias":"name","grain":"none"}],
                "measures":[],"filters":[],"order_by":[{"alias":"name","direction":"asc"}]
            }}]
        });
        let source = verified(&artifact(&task, app).unwrap()).unwrap();
        assert_eq!(source.app.default_days, None);
        assert!(!source.sql[0].contains("$2"));
    }
}
