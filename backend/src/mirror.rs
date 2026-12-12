use std::{env, fmt, sync::LazyLock, time::Duration};

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{PgPool, postgres::PgPoolOptions};

const MAX_ROWS: u32 = 500;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MirrorError {
    Forbidden,
    Invalid,
    Unavailable,
    Timeout,
}

impl fmt::Display for MirrorError {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        output.write_str(match self {
            Self::Forbidden => "Área ou filial fora do escopo de leitura do espelho.",
            Self::Invalid => "A consulta usa parâmetros ou colunas inválidos para o espelho.",
            Self::Unavailable => "Espelho de dados indisponível.",
            Self::Timeout => "A consulta ao espelho excedeu o tempo limite.",
        })
    }
}

impl std::error::Error for MirrorError {}

impl From<sqlx::Error> for MirrorError {
    fn from(error: sqlx::Error) -> Self {
        match error {
            sqlx::Error::PoolTimedOut => Self::Timeout,
            sqlx::Error::Database(issue) => match issue.code().as_deref() {
                Some("57014") => Self::Timeout,
                Some("42703" | "42804" | "42883" | "22P02" | "22007") => Self::Invalid,
                _ => Self::Unavailable,
            },
            _ => Self::Unavailable,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Query {
    table: String,
    dimensions: Vec<Dimension>,
    measures: Vec<Measure>,
    filters: Vec<Filter>,
    order_by: Vec<Order>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Dimension {
    column: String,
    alias: String,
    grain: Grain,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Grain {
    None,
    Day,
    Month,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Measure {
    operation: Aggregate,
    column: Option<String>,
    alias: String,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Aggregate {
    Count,
    Sum,
    Avg,
    Min,
    Max,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Filter {
    column: String,
    operator: Comparison,
    value: String,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Comparison {
    Eq,
    Ne,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Order {
    alias: String,
    direction: Direction,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Direction {
    Asc,
    Desc,
}

struct Dataset {
    name: &'static str,
    source: &'static str,
    date_column: Option<&'static str>,
    description: &'static str,
}

const DATASETS: &[Dataset] = &[
    Dataset {
        name: "invoices",
        source: "SF2",
        date_column: Some("issued_on"),
        description: "Cabeçalhos válidos ou cancelados por data de emissão. Excluídos logicamente não aparecem. O campo status tem os valores issued e cancelled. Para valor emitido some total_cents apenas de issued. Para contar documentos use count sem coluna.",
    },
    Dataset {
        name: "customers",
        source: "SA1",
        date_column: None,
        description: "Clientes ativos por filial, com código e nome. Cadastro atual, sem histórico de datas.",
    },
    Dataset {
        name: "products",
        source: "SB1",
        date_column: None,
        description: "Produtos ativos por filial, com código e nome. Cadastro atual, sem histórico de datas.",
    },
    Dataset {
        name: "purchase_orders",
        source: "SC7",
        date_column: Some("ordered_on"),
        description: "Itens de pedidos de compra por data do pedido. Para contagens, cada registro corresponde a um item.",
    },
    Dataset {
        name: "inventory",
        source: "SB2 e SB1",
        date_column: None,
        description: "Saldo atual por filial e produto. Quantity representa quantidade agregada no instante da consulta.",
    },
];

pub fn pool() -> Result<PgPool, MirrorError> {
    static POOL: LazyLock<Result<PgPool, MirrorError>> = LazyLock::new(|| {
        let url = env::var("ERP_DATABASE_URL").map_err(|_| MirrorError::Unavailable)?;
        Ok(PgPoolOptions::new()
            .max_connections(4)
            .acquire_timeout(Duration::from_secs(4))
            .connect_lazy(&url)?)
    });
    POOL.clone()
}

pub async fn branches() -> Result<Vec<String>, MirrorError> {
    Ok(
        sqlx::query_scalar("SELECT id FROM api.branches ORDER BY id")
            .fetch_all(&pool()?)
            .await?,
    )
}

pub async fn schema(pool: &PgPool, area: &str) -> Result<Value, MirrorError> {
    if !crate::auth::AREAS.iter().any(|(code, _)| *code == area) {
        return Err(MirrorError::Forbidden);
    }
    let allowed = DATASETS.iter();
    let names: Vec<_> = allowed.clone().map(|entry| entry.name).collect();
    let columns = sqlx::query_as::<_, (String, String, String)>(
        "SELECT table_name, column_name, data_type FROM information_schema.columns
         WHERE table_schema = 'data_app' AND table_name = ANY($1)
         ORDER BY table_name, ordinal_position",
    )
    .bind(&names)
    .fetch_all(pool)
    .await?;
    let datasets: Vec<_> = allowed
        .filter_map(|entry| {
            let fields: Vec<_> = columns
                .iter()
                .filter(|(name, _, _)| name == entry.name)
                .map(|(_, column, kind)| json!({"name": column, "type": kind}))
                .collect();
            (!fields.is_empty()).then(|| {
                json!({
                    "table": entry.name,
                    "source": entry.source,
                    "date_column": entry.date_column,
                    "description": entry.description,
                    "columns": fields
                })
            })
        })
        .collect();
    if !names.is_empty() && datasets.is_empty() {
        return Err(MirrorError::Unavailable);
    }
    Ok(json!({"datasets": datasets, "row_limit": MAX_ROWS}))
}

fn dataset(area: &str, query: &Query) -> Result<&'static Dataset, MirrorError> {
    let entry = DATASETS
        .iter()
        .find(|entry| entry.name == query.table)
        .ok_or(MirrorError::Invalid)?;
    if !crate::auth::AREAS.iter().any(|(code, _)| *code == area) {
        return Err(MirrorError::Forbidden);
    }
    Ok(entry)
}

fn identifier(name: &str) -> Result<String, MirrorError> {
    let mut bytes = name.bytes();
    if !(1..=48).contains(&name.len())
        || !bytes.next().is_some_and(|byte| byte.is_ascii_lowercase())
        || !bytes.all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
    {
        return Err(MirrorError::Invalid);
    }
    Ok(format!("\"{name}\""))
}

pub fn columns(query: &Query) -> Vec<&str> {
    query
        .dimensions
        .iter()
        .map(|item| item.alias.as_str())
        .chain(query.measures.iter().map(|item| item.alias.as_str()))
        .collect()
}

pub fn is_branch_dimension(query: &Query, alias: &str) -> bool {
    query
        .dimensions
        .iter()
        .any(|dimension| dimension.column == "branch_id" && dimension.alias == alias)
}

pub fn invoice_document_rows(query: &Query) -> bool {
    query.table == "invoices"
        && query.measures.is_empty()
        && ["branch_id", "document", "series", "issued_on", "status"]
            .iter()
            .all(|field| {
                query.dimensions.iter().any(|column| {
                    column.column == *field
                        && column.alias == *field
                        && matches!(column.grain, Grain::None)
                })
            })
}

pub fn has_date(area: &str, query: &Query) -> Result<bool, MirrorError> {
    Ok(dataset(area, query)?.date_column.is_some())
}

#[cfg(test)]
fn validate(area: &str, query: &Query) -> Result<(), MirrorError> {
    sql(area, query).map(|_| ())
}

pub fn sql(area: &str, query: &Query) -> Result<String, MirrorError> {
    let entry = dataset(area, query)?;
    let aliases = columns(query);
    if !(1..=12).contains(&aliases.len()) || query.filters.len() > 8 || query.order_by.len() > 12 {
        return Err(MirrorError::Invalid);
    }
    for (index, alias) in aliases.iter().enumerate() {
        if aliases[..index].contains(alias) {
            return Err(MirrorError::Invalid);
        }
    }

    let mut fields = Vec::with_capacity(aliases.len());
    for dimension in &query.dimensions {
        let column = identifier(&dimension.column)?;
        let alias = identifier(&dimension.alias)?;
        let expression = match dimension.grain {
            Grain::None => column,
            Grain::Day => format!("{column}::date"),
            Grain::Month => format!("date_trunc('month', {column}::timestamp)::date"),
        };
        fields.push(format!("{expression} AS {alias}"));
    }
    for measure in &query.measures {
        let operation = match measure.operation {
            Aggregate::Count => "count",
            Aggregate::Sum => "sum",
            Aggregate::Avg => "avg",
            Aggregate::Min => "min",
            Aggregate::Max => "max",
        };
        let column = match measure.column.as_deref() {
            Some(name) => identifier(name)?,
            None if matches!(measure.operation, Aggregate::Count) => "*".into(),
            None => return Err(MirrorError::Invalid),
        };
        fields.push(format!(
            "{operation}({column}) AS {}",
            identifier(&measure.alias)?
        ));
    }

    let mut statement = format!(
        "SELECT to_jsonb(result) FROM (SELECT {} FROM data_app.{} WHERE \"branch_id\" = ANY($1)",
        fields.join(", "),
        identifier(entry.name)?,
    );
    let mut parameter = 2;
    if let Some(date) = entry.date_column {
        statement.push_str(&format!(" AND {} BETWEEN $2 AND $3", identifier(date)?));
        parameter = 4;
    }
    for filter in &query.filters {
        if filter.value.len() > 256 || filter.value.contains('\0') {
            return Err(MirrorError::Invalid);
        }
        let operator = match filter.operator {
            Comparison::Eq => "=",
            Comparison::Ne => "<>",
        };
        statement.push_str(&format!(
            " AND {}::text {operator} ${parameter}",
            identifier(&filter.column)?,
        ));
        parameter += 1;
    }
    if !query.dimensions.is_empty() && !query.measures.is_empty() {
        let group_by: Vec<_> = (1..=query.dimensions.len())
            .map(|position| position.to_string())
            .collect();
        statement.push_str(&format!(" GROUP BY {}", group_by.join(", ")));
    }
    let mut order_by = Vec::new();
    for order in &query.order_by {
        if !aliases.contains(&order.alias.as_str()) {
            return Err(MirrorError::Invalid);
        }
        let direction = match order.direction {
            Direction::Asc => "ASC",
            Direction::Desc => "DESC",
        };
        order_by.push(format!("{} {direction}", identifier(&order.alias)?));
    }
    for alias in aliases.iter().take(query.dimensions.len()) {
        if !query.order_by.iter().any(|order| order.alias == *alias) {
            order_by.push(identifier(alias)?);
        }
    }
    if !order_by.is_empty() {
        statement.push_str(&format!(" ORDER BY {}", order_by.join(", ")));
    }
    statement.push_str(&format!(" LIMIT {MAX_ROWS}) AS result"));
    Ok(statement)
}

pub async fn run(
    pool: &PgPool,
    area: &str,
    query: &Query,
    branches: &[String],
    from: NaiveDate,
    to: NaiveDate,
) -> Result<Vec<Value>, MirrorError> {
    // The authenticated caller resolves and checks all selected branches.
    if !(0..90).contains(&(to - from).num_days())
        || branches.is_empty()
        || branches
            .iter()
            .any(|branch| branch.trim().is_empty() || branch.len() > 16)
    {
        return Err(MirrorError::Invalid);
    }
    let statement = sql(area, query)?;
    let entry = dataset(area, query)?;
    let mut tx = pool.begin().await?;
    sqlx::query("SET TRANSACTION READ ONLY")
        .execute(&mut *tx)
        .await?;
    sqlx::query("SET LOCAL statement_timeout = '3s'")
        .execute(&mut *tx)
        .await?;
    let mut execution = sqlx::query_scalar::<_, Value>(&statement).bind(branches);
    if entry.date_column.is_some() {
        execution = execution.bind(from).bind(to);
    }
    for filter in &query.filters {
        execution = execution.bind(&filter.value);
    }
    let rows = execution.fetch_all(&mut *tx).await?;
    tx.commit().await?;
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn invoice_plan() -> Value {
        json!({
            "table": "invoices",
            "dimensions": [{"column":"issued_on", "alias":"day", "grain":"day"}],
            "measures": [{"operation":"count", "column":null, "alias":"quantity"}],
            "filters": [{"column":"status", "operator":"eq", "value":"issued"}],
            "order_by": [{"alias":"day", "direction":"asc"}]
        })
    }

    #[test]
    fn binds_branch_dates_and_filter_for_invoice_aggregates() {
        let query = serde_json::from_value(invoice_plan()).unwrap();
        let result = sql("comercial", &query).unwrap();
        assert_eq!(columns(&query), ["day", "quantity"]);
        assert!(result.contains("FROM data_app.\"invoices\" WHERE \"branch_id\" = ANY($1) AND \"issued_on\" BETWEEN $2 AND $3"));
        assert!(result.contains("\"status\"::text = $4 GROUP BY 1 ORDER BY \"day\" ASC LIMIT 500"));
        assert!(!result.contains("issued'"));
    }

    #[test]
    fn reads_shared_data_but_rejects_unknown_areas_and_unsafe_identifiers() {
        let mut plan = invoice_plan();
        let query = serde_json::from_value(plan.clone()).unwrap();
        assert_eq!(validate("rh", &query), Ok(()));
        assert_eq!(validate("other", &query), Err(MirrorError::Forbidden));
        plan["measures"][0]["alias"] = json!("quantity\";delete");
        let query = serde_json::from_value(plan).unwrap();
        assert_eq!(validate("comercial", &query), Err(MirrorError::Invalid));
    }
}
