use crate::{ApiError, ApiResult, auth::Session, bad, forbidden, mirror, missing};
use axum::{
    Extension, Json, Router,
    extract::{Path, Query},
    http::{StatusCode, header},
    response::IntoResponse,
    routing::{get, post},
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
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    features: Vec<Feature>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    replaces_tab: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    program: Option<crate::extension_code::Program>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
enum Feature {
    PrintPdf,
    InvoicePdf,
    Xlsx,
    Theme,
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
    #[serde(default)]
    branch_comparison: bool,
    #[serde(default)]
    individual_invoice_pdf: bool,
    #[serde(default)]
    custom_code: bool,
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
        (
            "features",
            list(choices(&["print_pdf", "invoice_pdf", "xlsx", "theme"])),
        ),
        ("replaces_tab", json!({"type":["string","null"]})),
        (
            "program",
            json!({"anyOf":[object(&[
            ("files", list(object(&[("name", text()), ("source",text())]))),
            ("upload_label", json!({"type":["string","null"]})),
            ("sample_csv", json!({"type":["string","null"]})),
        ]), {"type":"null"}]}),
        ),
        ("widgets", list(widget)),
        (
            "datasets",
            list(object(&[("id", text()), ("query", query)])),
        ),
    ]);
    object(&[
        (
            "outcome",
            choices(&[
                "success",
                "blocked",
                "needs_specification",
                "needs_platform",
            ]),
        ),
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
        let checks: Option<BuildChecks> = serde_json::from_value(value.clone())
            .map_err(|_| "Os critérios automáticos da proposta são inválidos")?;
        let legacy_comparison = value.get("branch_comparison").is_none()
            && task["spec"]["acceptance_criteria"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .any(|criterion| {
                    let criterion = criterion.to_lowercase();
                    criterion.contains("comparação por filial")
                        || criterion.contains("comparação entre filiais")
                });
        if (legacy_comparison
            || checks
                .as_ref()
                .is_some_and(|checks| checks.branch_comparison))
            && !self.widgets.iter().any(|widget| {
                widget.kind == WidgetKind::Bar
                    && self.datasets.iter().any(|dataset| {
                        dataset.id == widget.dataset
                            && mirror::is_branch_dimension(&dataset.query, &widget.category)
                    })
            })
        {
            return Err("A proposta exige uma comparação por filial com agrupamento em branch_id");
        }
        let Some(checks) = checks else {
            return Ok(());
        };
        if checks.custom_code && self.program.is_none() {
            return Err("A proposta exige código próprio para implementar o fluxo da área");
        }
        if checks.individual_invoice_pdf && !self.features.contains(&Feature::InvoicePdf) {
            return Err("A proposta exige um PDF individual para as notas emitidas");
        }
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
            if *kind == WidgetKind::Table && self.program.is_some() {
                continue;
            }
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
            || self.widgets.len() > 8
            || (self.widgets.is_empty() && self.program.is_none())
            || self.datasets.len() > 6
            || (self.datasets.is_empty() && self.program.is_none())
            || self.features.iter().collect::<HashSet<_>>().len() != self.features.len()
        {
            return Err("A definição contém título, período, atualização ou layout inválido");
        }
        if let Some(program) = &self.program {
            program.validate()?;
        }
        if self
            .replaces_tab
            .as_deref()
            .is_some_and(|tab| !editable_tabs(area).contains(&tab))
        {
            return Err("A aba indicada não é uma tela de dados editável desta área");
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
            if self.program.is_none()
                && !self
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
        if self.features.contains(&Feature::InvoicePdf)
            && !self
                .widgets
                .iter()
                .any(|widget| self.invoice_pdf_table(widget))
        {
            return Err(
                "O PDF individual exige uma tabela de notas com filial, documento, série, emissão e status",
            );
        }
        Ok(statements)
    }

    fn invoice_pdf_table(&self, widget: &Widget) -> bool {
        widget.kind == WidgetKind::Table
            && self.datasets.iter().any(|dataset| {
                dataset.id == widget.dataset && mirror::invoice_document_rows(&dataset.query)
            })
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
                &filters.branch_ids,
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

    async fn run_code(
        &self,
        snapshot: &Value,
        filters: &Filters,
        csv: Option<&str>,
        action: Option<&str>,
    ) -> Result<Vec<crate::extension_code::Section>, &'static str> {
        let program = self
            .program
            .clone()
            .ok_or("Esta tela não tem código próprio")?;
        if csv.is_some() && program.upload_label.is_none() {
            return Err("Esta tela não recebe arquivos");
        }
        let rows = crate::extension_code::csv_rows(csv)?;
        let mut data =
            json!({"datasets":snapshot["datasets"],"filters":filters,"upload":rows,"action":null});
        let action = action.map(str::to_owned);
        tokio::task::spawn_blocking(move || {
            let initial = program.view(data.clone())?;
            let Some(action) = action else {
                return Ok(initial);
            };
            if !initial.iter().any(|section| section.has_button(&action)) {
                return Err("A ação não está disponível nesta tela.");
            }
            data["action"] = json!(action);
            program.view(data)
        })
        .await
        .map_err(|_| "A execução da tela não concluiu")?
    }

    async fn check_code(
        &self,
        snapshot: &Value,
        filters: &Filters,
        requires_table: bool,
    ) -> Result<(), &'static str> {
        if let Some(program) = &self.program {
            let empty = self.run_code(snapshot, filters, None, None).await?;
            let sections = if let Some(sample) = program.sample_csv.as_deref() {
                self.run_code(snapshot, filters, Some(sample), None).await?
            } else {
                empty
            };
            if requires_table
                && !self
                    .widgets
                    .iter()
                    .any(|widget| widget.kind == WidgetKind::Table)
                && !sections.iter().any(|section| section.has_table())
            {
                return Err("O código não exibiu a tabela exigida no cenário de teste");
            }
        }
        Ok(())
    }
}

fn editable_tabs(area: &str) -> &'static [&'static str] {
    match area {
        "comercial" => &["invoices", "customers", "dashboard"],
        "faturamento" | "fiscal" => &["invoices"],
        "compras" => &["orders"],
        "supply" => &["inventory", "products"],
        _ => &[],
    }
}

pub fn previous_application(artifact: &Value) -> Value {
    verified(artifact).map_or(Value::Null, |source| json!(source.app))
}

pub fn authoring_tabs(area: &str) -> &'static [&'static str] {
    editable_tabs(area)
}

pub async fn area_extensions(
    pool: &PgPool,
    area: &str,
    exclude: Uuid,
) -> Result<Vec<Value>, sqlx::Error> {
    let artifacts: Vec<Value> = sqlx::query_scalar("SELECT published_artifact FROM tasks
        WHERE area=$1 AND id<>$2 AND published_artifact IS NOT NULL ORDER BY updated_at DESC LIMIT 5")
        .bind(area).bind(exclude).fetch_all(pool).await?;
    let mut result = Vec::new();
    for source in artifacts.iter().filter_map(verified) {
        result.push(json!({
            "path":path(&source.area,source.task_id),"title":source.app.title,
            "widgets":source.app.widgets,"features":source.app.features,
            "program_files":source.app.program.as_ref().map(|program| program.references())
        }));
    }
    Ok(result)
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
    let sql = source.app.validate(&source.area).ok()?;
    let legacy_sql = || {
        sql.iter()
            .map(|statement| {
                statement.replace("WHERE \"branch_id\" = ANY($1)", "WHERE \"branch_id\" = $1")
            })
            .eq(source.sql.iter().cloned())
    };
    if source.schema_version != 1
        || artifact["path"] != path(&source.area, source.task_id)
        || (sql != source.sql && !legacy_sql())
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
                branch_ids: mirror::branches()
                    .await
                    .map_err(|error| error.to_string())?,
                date_from: today
                    - chrono::Duration::days(source.app.default_days.unwrap_or(30) - 1),
                date_to: today,
            };
            let snapshot = source
                .app
                .data(&pool, &source.area, &filters)
                .await
                .map_err(|error| format!("Extensão {id}: {error}"))?;
            source
                .app
                .check_code(&snapshot, &filters, false)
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
    if branches.is_empty() {
        return Err("O solicitante não tem filial autorizada");
    }
    let today = Utc::now()
        .with_timezone(&chrono_tz::America::Sao_Paulo)
        .date_naive();
    let filters = Filters {
        branch_ids: branches.to_vec(),
        date_from: today - chrono::Duration::days(source.app.default_days.unwrap_or(30) - 1),
        date_to: today,
    };
    let pool = mirror::pool().map_err(|_| "Conexão com o espelho indisponível")?;
    let snapshot = source.app.data(&pool, &source.area, &filters).await?;
    let requires_table = task["spec"]["build_checks"]["required_widgets"]
        .as_array()
        .is_some_and(|widgets| widgets.iter().any(|kind| kind == "table"));
    source
        .app
        .check_code(&snapshot, &filters, requires_table)
        .await?;
    Ok(())
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Filters {
    branch_ids: Vec<String>,
    date_from: NaiveDate,
    date_to: NaiveDate,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DataFilters {
    branch_id: Option<String>,
    branch_ids: Option<Vec<String>>,
    date_from: NaiveDate,
    date_to: NaiveDate,
    upload_csv: Option<String>,
    action: Option<String>,
}

#[derive(Deserialize)]
struct AppList {
    area: String,
}

pub fn routes<S: Clone + Send + Sync + 'static>() -> Router<S> {
    Router::new()
        .route("/api/generated-apps", get(list))
        .route("/api/generated-apps/{id}", get(definition).post(data))
        .route("/api/generated-apps/{id}/xlsx", post(export_xlsx))
        .route(
            "/api/generated-apps/{id}/invoice-pdf",
            post(export_invoice_pdf),
        )
}

const UNAVAILABLE: ApiError = ApiError(
    StatusCode::SERVICE_UNAVAILABLE,
    "Consulta ao espelho indisponível",
);

async fn published(pool: &PgPool, session: &Session, id: Uuid) -> ApiResult<Source> {
    let artifact: Option<Value> = sqlx::query_scalar(
        "SELECT published_artifact FROM tasks WHERE id=$1 AND kind='generated_app' AND published_artifact IS NOT NULL",
    ).bind(id).fetch_optional(pool).await?;
    if let Some(artifact) = artifact {
        let source = verified(&artifact).ok_or_else(missing)?;
        session.user.area(&source.area)?;
        return Ok(source);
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
    let artifacts: Vec<Value> = sqlx::query_scalar(
        "SELECT published_artifact FROM tasks
        WHERE area=$1 AND kind='generated_app' AND published_artifact IS NOT NULL
        ORDER BY updated_at DESC LIMIT 100",
    )
    .bind(&filter.area)
    .fetch_all(&pool)
    .await?;
    let mut apps: Vec<Value> = artifacts.iter().filter_map(verified)
        .map(|source| json!({"id":source.task_id,"title":source.app.title,"replaces_tab":source.app.replaces_tab}))
        .collect();
    for (id, source) in installed() {
        if source.area == filter.area && !apps.iter().any(|entry| entry["id"] == id.to_string()) {
            apps.push(
                json!({"id":id,"title":source.app.title,"replaces_tab":source.app.replaces_tab}),
            );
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
    let widgets: Vec<_> = source
        .app
        .widgets
        .iter()
        .map(|widget| {
            let mut view = json!(widget);
            view["branch_comparison"] = json!(
                source
                    .app
                    .datasets
                    .iter()
                    .find(|dataset| dataset.id == widget.dataset)
                    .is_some_and(|dataset| mirror::is_branch_dimension(
                        &dataset.query,
                        &widget.category
                    ))
            );
            view["invoice_pdf"] = json!(
                source.app.features.contains(&Feature::InvoicePdf)
                    && source.app.invoice_pdf_table(widget)
            );
            view
        })
        .collect();
    Ok(Json(json!({"title":source.app.title,"area":source.area,
        "default_days":source.app.default_days,"refresh_seconds":source.app.refresh_seconds,
        "widgets":widgets,"features":source.app.features,
        "upload_label":source.app.program.as_ref().and_then(|program| program.upload_label.as_deref())})))
}

async fn data(
    Extension(pool): Extension<PgPool>,
    Extension(session): Extension<Session>,
    Path(id): Path<Uuid>,
    Json(filters): Json<DataFilters>,
) -> ApiResult<Json<Value>> {
    let source = published(&pool, &session, id).await?;
    Ok(Json(snapshot(&source, &session, filters).await?))
}

async fn snapshot(source: &Source, session: &Session, filters: DataFilters) -> ApiResult<Value> {
    let request_csv = filters.upload_csv;
    let action = filters.action;
    let mut branch_ids = match (filters.branch_id, filters.branch_ids) {
        (Some(branch), None) => vec![branch],
        (None, Some(branches)) => branches,
        (None, None) => session.user.branches.clone(),
        (Some(_), Some(_)) => return Err(bad("Informe apenas uma seleção de filiais.")),
    };
    if branch_ids.is_empty()
        || branch_ids.len() > session.user.branches.len()
        || branch_ids
            .iter()
            .any(|branch| !session.user.branches.contains(branch))
    {
        return Err(forbidden());
    }
    branch_ids.sort_unstable();
    branch_ids.dedup();
    if !(0..90).contains(&(filters.date_to - filters.date_from).num_days()) {
        return Err(bad("Informe um intervalo de 1 a 90 dias."));
    }
    let mirror = mirror::pool().map_err(|_| UNAVAILABLE)?;
    let filters = Filters {
        branch_ids,
        date_from: filters.date_from,
        date_to: filters.date_to,
    };
    let mut result = source
        .app
        .data(&mirror, &source.area, &filters)
        .await
        .map_err(|_| UNAVAILABLE)?;
    if source.app.program.is_some() {
        let sections = source
            .app
            .run_code(&result, &filters, request_csv.as_deref(), action.as_deref())
            .await
            .map_err(bad)?;
        result["sections"] = json!(sections);
    } else if request_csv.is_some() || action.is_some() {
        return Err(bad("Esta tela não recebe arquivos ou ações personalizadas"));
    }
    Ok(result)
}

async fn export_xlsx(
    Extension(pool): Extension<PgPool>,
    Extension(session): Extension<Session>,
    Path(id): Path<Uuid>,
    Json(filters): Json<DataFilters>,
) -> ApiResult<impl IntoResponse> {
    let source = published(&pool, &session, id).await?;
    if !source.app.features.contains(&Feature::Xlsx) {
        return Err(missing());
    }
    let title = source.app.title.clone();
    let period = source.app.default_days.map(|_| {
        format!(
            "Período: {} a {}",
            filters.date_from.format("%d/%m/%Y"),
            filters.date_to.format("%d/%m/%Y")
        )
    });
    let result = snapshot(&source, &session, filters).await?;
    let bytes = tokio::task::spawn_blocking(move || workbook(&result, &title, period.as_deref()))
        .await
        .map_err(|_| UNAVAILABLE)?
        .map_err(|_| UNAVAILABLE)?;
    Ok((
        [
            (
                header::CONTENT_TYPE,
                "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
            ),
            (
                header::CONTENT_DISPOSITION,
                "attachment; filename=\"dados.xlsx\"",
            ),
        ],
        bytes,
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct InvoicePdfInput {
    branch_id: String,
    document: String,
    series: String,
    issued_on: NaiveDate,
}

async fn export_invoice_pdf(
    Extension(pool): Extension<PgPool>,
    Extension(session): Extension<Session>,
    Path(id): Path<Uuid>,
    Json(input): Json<InvoicePdfInput>,
) -> ApiResult<impl IntoResponse> {
    let source = published(&pool, &session, id).await?;
    if !source.app.features.contains(&Feature::InvoicePdf) {
        return Err(missing());
    }
    if !session.user.branches.contains(&input.branch_id) {
        return Err(forbidden());
    }
    if !label(&input.document)
        || input.document.len() > 32
        || input.series.chars().any(char::is_control)
        || input.series.len() > 16
    {
        return Err(bad("Identificação da nota inválida."));
    }
    let invoice = crate::invoice_pdf::find(
        &mirror::pool().map_err(|_| UNAVAILABLE)?,
        &input.branch_id,
        &input.document,
        &input.series,
        input.issued_on,
    )
    .await
    .map_err(|_| UNAVAILABLE)?
    .ok_or_else(missing)?;
    let name = format!(
        "nota-simulada-{}-{}-{}.pdf",
        input.branch_id, input.series, input.document
    );
    Ok(crate::files::attachment(
        &name,
        "application/pdf",
        crate::invoice_pdf::render(&invoice),
    ))
}

fn workbook(
    result: &Value,
    title: &str,
    period: Option<&str>,
) -> Result<Vec<u8>, rust_xlsxwriter::XlsxError> {
    let mut workbook = rust_xlsxwriter::Workbook::new();
    for (index, (dataset, rows)) in result["datasets"]
        .as_object()
        .into_iter()
        .flatten()
        .enumerate()
    {
        let sheet = workbook
            .add_worksheet()
            .set_name(format!("Dados {}", index + 1))?;
        sheet.write_string(0, 0, title)?;
        let mut row = 1;
        if let Some(period) = period {
            sheet.write_string(row, 0, period)?;
            row += 1;
        }
        sheet.write_string(row, 0, dataset)?;
        let header_row = row + 1;
        let rows = rows.as_array().map_or(&[][..], Vec::as_slice);
        let columns: std::collections::BTreeSet<_> = rows
            .iter()
            .filter_map(Value::as_object)
            .flat_map(|row| row.keys())
            .collect();
        for (column, key) in columns.into_iter().enumerate() {
            sheet.write_string(header_row, column as u16, key)?;
            for (index, row) in rows.iter().enumerate() {
                let (y, x) = (header_row + index as u32 + 1, column as u16);
                if let Some(value) = row[key].as_f64() {
                    sheet.write_number(y, x, value)?;
                } else if let Some(value) = row[key].as_str() {
                    sheet.write_string(y, x, value)?;
                }
            }
        }
    }
    workbook.save_to_buffer()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn area_program_receives_effective_filters_and_action() {
        let task = json!({"id":Uuid::new_v4(),"area":"financeiro","spec":{}});
        let app = json!({
            "title":"Filtros ativos","default_days":7,"refresh_seconds":0,"widgets":[],
            "datasets":[{"id":"notes","query":{"table":"invoices",
                "dimensions":[{"column":"document","alias":"document","grain":"none"}],
                "measures":[],"filters":[],"order_by":[]}}],
            "program":{"upload_label":null,"sample_csv":null,"files":[{"name":"filtros.js",
                "source":"function render({filters,action}, ui) { const text = [filters.branch_ids.join(','), filters.date_from, filters.date_to, action].join('|'); return [ui.withButtons(ui.text('Filtros', text), ui.button('mostrar_filtros', 'Mostrar filtros'))]; }"}]}
        });
        let source = verified(&artifact(&task, app).unwrap()).unwrap();
        let filters = Filters {
            branch_ids: vec!["01".into(), "03".into()],
            date_from: NaiveDate::from_ymd_opt(2026, 12, 5).unwrap(),
            date_to: NaiveDate::from_ymd_opt(2026, 12, 11).unwrap(),
        };
        let snapshot = json!({"datasets":{"notes":[]}});
        let sections = source
            .app
            .run_code(&snapshot, &filters, None, Some("mostrar_filtros"))
            .await
            .unwrap();
        assert_eq!(
            json!(sections)[0]["text"],
            "01,03|2026-12-05|2026-12-11|mostrar_filtros"
        );
    }

    #[tokio::test]
    #[ignore = "requires a seeded read-only mirror via MCP_TEST_DATABASE_URL"]
    async fn generated_snapshot_compares_selected_branches() {
        let url = std::env::var("MCP_TEST_DATABASE_URL").unwrap();
        let pool = PgPool::connect(&url).await.unwrap();
        let task = json!({"id":Uuid::new_v4(),"area":"rh",
            "spec":{"acceptance_criteria":["A comparação por filial deve mostrar o volume."]}});
        let spec = json!({
            "title":"Notas por filial","default_days":30,"refresh_seconds":300,"features":["xlsx"],
            "widgets":[{"kind":"bar","title":"Comparação","dataset":"notes","category":"branch","value":"quantity","format":"number"}],
            "datasets":[{"id":"notes","query":{"table":"invoices","dimensions":[{"column":"branch_id","alias":"branch","grain":"none"}],
                "measures":[{"operation":"count","column":null,"alias":"quantity"}],
                "filters":[{"column":"status","operator":"eq","value":"issued"}],"order_by":[]}}]
        });
        let mut wrong = spec.clone();
        wrong["replaces_tab"] = json!("orders");
        assert!(artifact(&task, wrong).is_err());
        let source = verified(&artifact(&task, spec).unwrap()).unwrap();
        let date = Utc::now()
            .with_timezone(&chrono_tz::America::Sao_Paulo)
            .date_naive();
        let filters = Filters {
            branch_ids: vec!["01".into(), "03".into()],
            date_from: date - chrono::Duration::days(30),
            date_to: date,
        };
        let output = source.app.data(&pool, "rh", &filters).await.unwrap();
        let rows = output["datasets"]["notes"].as_array().unwrap();
        assert_eq!(
            rows.iter()
                .map(|row| row["branch"].as_str().unwrap())
                .collect::<Vec<_>>(),
            ["01", "03"]
        );
        assert!(rows.iter().all(|row| row["quantity"].as_i64().unwrap() > 0));
        let xlsx = workbook(&output, "NF", Some("Período: 01/12/2026 a 11/12/2026")).unwrap();
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(xlsx)).unwrap();
        let mut text = String::new();
        std::io::Read::read_to_string(
            &mut archive.by_name("xl/sharedStrings.xml").unwrap(),
            &mut text,
        )
        .unwrap();
        assert!(text.contains("Período: 01/12/2026 a 11/12/2026"));
        assert!(
            !sqlx::query_scalar::<_, bool>(
                "SELECT has_table_privilege(current_user, c.oid, 'INSERT, UPDATE, DELETE') FROM pg_class c JOIN pg_namespace n ON n.oid=c.relnamespace WHERE n.nspname='fixture' AND c.relname='sf2'"
            )
            .fetch_one(&pool)
            .await
            .unwrap()
        );
    }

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
