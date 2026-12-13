use std::time::Duration;

use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use sqlx::PgPool;

use crate::Identity;

pub(crate) const TIMEZONE: &str = "America/Sao_Paulo";

#[derive(Clone, Copy, Debug)]
pub(crate) struct ToolError {
    pub code: &'static str,
    pub message: &'static str,
}

const FORBIDDEN: ToolError = ToolError {
    code: "forbidden",
    message: "Área ou filial fora do escopo autorizado.",
};
const INVALID: ToolError = ToolError {
    code: "invalid_arguments",
    message: "Parâmetros inválidos para a consulta.",
};
const UNAVAILABLE: ToolError = ToolError {
    code: "unavailable",
    message: "O ERP de demonstração está indisponível.",
};
const TIMEOUT: ToolError = ToolError {
    code: "timeout",
    message: "A consulta ultrapassou o prazo máximo.",
};

impl From<sqlx::Error> for ToolError {
    fn from(error: sqlx::Error) -> Self {
        match error {
            sqlx::Error::PoolTimedOut => TIMEOUT,
            sqlx::Error::Database(ref issue) if issue.code().as_deref() == Some("57014") => TIMEOUT,
            _ => UNAVAILABLE,
        }
    }
}

pub(crate) fn allowed(area: &str, tool: &str) -> bool {
    match tool {
        "list_branches" => true,
        "count_invoices" | "list_invoices" | "invoice_summary" => {
            matches!(
                area,
                "comercial"
                    | "faturamento"
                    | "financeiro"
                    | "fiscal"
                    | "contabilidade"
                    | "ti"
                    | "direcao"
            )
        }
        "search_customers" => matches!(area, "comercial" | "faturamento" | "ti" | "direcao"),
        "search_products" => matches!(
            area,
            "comercial" | "pricing" | "compras" | "supply" | "logistica" | "ti" | "direcao"
        ),
        "list_purchase_orders" => matches!(area, "compras" | "ti" | "direcao"),
        "get_inventory_summary" => {
            matches!(area, "compras" | "supply" | "logistica" | "ti" | "direcao")
        }
        _ => false,
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Empty {}

#[derive(Deserialize, Serialize)]
struct Period {
    branch_id: String,
    date_from: NaiveDate,
    date_to: NaiveDate,
}

impl Period {
    fn authorize(&self, identity: &Identity) -> Result<(), ToolError> {
        authorize_branch(identity, &self.branch_id)?;
        if !(0..90).contains(&(self.date_to - self.date_from).num_days()) {
            return Err(ToolError {
                code: INVALID.code,
                message: "Informe um intervalo de 1 a 90 dias.",
            });
        }
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CountArgs {
    #[serde(flatten)]
    period: Period,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "snake_case")]
enum GroupBy {
    #[default]
    Day,
    Branch,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SummaryArgs {
    #[serde(flatten)]
    period: Period,
    #[serde(default)]
    group_by: GroupBy,
}

#[derive(Deserialize)]
struct Pagination {
    #[serde(default = "first_page")]
    page: i64,
    #[serde(default = "default_limit")]
    limit: i64,
}

const fn first_page() -> i64 {
    1
}
const fn default_limit() -> i64 {
    20
}

impl Pagination {
    fn offset(&self) -> Result<i64, ToolError> {
        if !(1..=1000).contains(&self.page) || !(1..=100).contains(&self.limit) {
            return Err(INVALID);
        }
        Ok((self.page - 1) * self.limit)
    }

    fn annotate(&self, value: &mut Value) {
        value["page"] = json!(self.page);
        value["limit"] = json!(self.limit);
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ListArgs {
    #[serde(flatten)]
    period: Period,
    #[serde(flatten)]
    pagination: Pagination,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SearchArgs {
    query: String,
    #[serde(flatten)]
    pagination: Pagination,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct InventoryArgs {
    branch_id: String,
    product: Option<String>,
}

fn args<T: DeserializeOwned>(arguments: Value) -> Result<T, ToolError> {
    serde_json::from_value(arguments).map_err(|_| INVALID)
}

fn authorize_branch(identity: &Identity, branch: &str) -> Result<(), ToolError> {
    if !crate::auth::valid_branch_id(branch) {
        return Err(INVALID);
    }
    if !identity.branches.iter().any(|allowed| allowed == branch) {
        return Err(FORBIDDEN);
    }
    Ok(())
}

pub(crate) async fn call(
    pool: &PgPool,
    identity: &Identity,
    tool: &str,
    arguments: Value,
    now: DateTime<Utc>,
) -> Result<Value, ToolError> {
    if !identity.all_read_tools && !allowed(&identity.area, tool) {
        return Err(FORBIDDEN);
    }
    let mut value = tokio::time::timeout(
        Duration::from_secs(4),
        execute(pool, identity, tool, arguments),
    )
    .await
    .map_err(|_| TIMEOUT)??;
    value["as_of"] = json!(now.to_rfc3339());
    Ok(value)
}

async fn execute(
    pool: &PgPool,
    identity: &Identity,
    tool: &str,
    arguments: Value,
) -> Result<Value, ToolError> {
    match tool {
        "list_branches" => {
            args::<Empty>(arguments)?;
            let items: Value = sqlx::query_scalar("SELECT coalesce(jsonb_agg(to_jsonb(branches) ORDER BY id), '[]') FROM api.branches WHERE id=ANY($1)")
                .bind(&identity.branches).fetch_one(pool).await?;
            Ok(json!({"items":items}))
        }
        "count_invoices" => {
            let CountArgs { period } = args(arguments)?;
            period.authorize(identity)?;
            let count: i64 = sqlx::query_scalar("SELECT count(*) FROM api.invoices WHERE branch_id=$1 AND issued_on BETWEEN $2 AND $3")
                .bind(&period.branch_id).bind(period.date_from).bind(period.date_to).fetch_one(pool).await?;
            Ok(with_period(json!({"count":count}), &period, "SF2"))
        }
        "invoice_summary" => {
            let SummaryArgs { period, group_by } = args(arguments)?;
            period.authorize(identity)?;
            invoice_summary(pool, period, group_by).await
        }
        "list_invoices" | "list_purchase_orders" => {
            let ListArgs { period, pagination } = args(arguments)?;
            period.authorize(identity)?;
            list_documents(pool, tool, period, pagination).await
        }
        "search_customers" | "search_products" => {
            search(pool, identity, tool, args(arguments)?).await
        }
        "get_inventory_summary" => inventory(pool, identity, args(arguments)?).await,
        crate::analytics::CATALOG | crate::analytics::REPORT => {
            crate::analytics::call(pool, identity, tool, arguments).await
        }
        _ => Err(INVALID),
    }
}

fn with_period(mut value: Value, period: &Period, source: &str) -> Value {
    value["filters"] = json!(period);
    value["source"] = json!(source);
    value["timezone"] = json!(TIMEZONE);
    value
}

async fn invoice_summary(
    pool: &PgPool,
    period: Period,
    group_by: GroupBy,
) -> Result<Value, ToolError> {
    let value: Value = sqlx::query_scalar(
        r#"
        WITH grouped AS (
            SELECT CASE WHEN $4 THEN issued_on::text ELSE branch_id END AS key,
                   count(*) AS count, sum(total_cents)::bigint AS total_cents
            FROM api.invoices WHERE branch_id=$1 AND issued_on BETWEEN $2 AND $3
            GROUP BY 1
        ) SELECT jsonb_build_object(
            'count', coalesce(sum(count), 0),
            'total_cents', coalesce(sum(total_cents), 0),
            'cancelled_count', (
                SELECT coalesce(sum(cancelled_count), 0)::bigint
                FROM api.invoice_cancellations WHERE branch_id=$1 AND issued_on BETWEEN $2 AND $3
            ),
            'series', coalesce(jsonb_agg(to_jsonb(grouped) ORDER BY key), '[]')
        ) FROM grouped
    "#,
    )
    .bind(&period.branch_id)
    .bind(period.date_from)
    .bind(period.date_to)
    .bind(matches!(group_by, GroupBy::Day))
    .fetch_one(pool)
    .await?;
    Ok(with_period(value, &period, "SF2"))
}

async fn list_documents(
    pool: &PgPool,
    tool: &str,
    period: Period,
    page: Pagination,
) -> Result<Value, ToolError> {
    let (sql, source) = if tool == "list_invoices" {
        (
            r#"
            WITH matching AS (SELECT * FROM api.invoices WHERE branch_id=$1 AND issued_on BETWEEN $2 AND $3),
                 rows AS (SELECT * FROM matching ORDER BY issued_on DESC, document, series, customer_code LIMIT $4 OFFSET $5)
            SELECT jsonb_build_object('count', count(*), 'total_cents', coalesce(sum(total_cents), 0),
                'items', coalesce((SELECT jsonb_agg(to_jsonb(rows) ORDER BY issued_on DESC, document, series, customer_code) FROM rows), '[]'))
            FROM matching
        "#,
            "SF2",
        )
    } else {
        (
            r#"
            WITH matching AS (SELECT * FROM api.purchase_orders WHERE branch_id=$1 AND ordered_on BETWEEN $2 AND $3),
                 rows AS (SELECT * FROM matching ORDER BY ordered_on DESC, order_number, item LIMIT $4 OFFSET $5)
            SELECT jsonb_build_object('count', count(*),
                'items', coalesce((SELECT jsonb_agg(to_jsonb(rows) ORDER BY ordered_on DESC, order_number, item) FROM rows), '[]'))
            FROM matching
        "#,
            "SC7",
        )
    };
    let mut value: Value = sqlx::query_scalar(sql)
        .bind(&period.branch_id)
        .bind(period.date_from)
        .bind(period.date_to)
        .bind(page.limit)
        .bind(page.offset()?)
        .fetch_one(pool)
        .await?;
    page.annotate(&mut value);
    Ok(with_period(value, &period, source))
}

async fn search(
    pool: &PgPool,
    identity: &Identity,
    tool: &str,
    search: SearchArgs,
) -> Result<Value, ToolError> {
    let query = search.query.trim();
    if query.is_empty() || query.chars().count() > 100 || query.contains('\0') {
        return Err(INVALID);
    }
    let (view, source) = if tool == "search_customers" {
        ("api.customers", "SA1")
    } else {
        ("api.products", "SB1")
    };
    // The view comes from the code-owned two-entry allowlist above. Values use bind parameters.
    let sql = format!(
        r#"
        WITH matching AS (SELECT * FROM {view} WHERE branch_id=ANY($1) AND strpos(lower(code || ' ' || name), lower($2)) > 0),
             rows AS (SELECT * FROM matching ORDER BY branch_id, code LIMIT $3 OFFSET $4)
        SELECT jsonb_build_object('count', count(*),
            'items', coalesce((SELECT jsonb_agg(to_jsonb(rows) ORDER BY branch_id, code) FROM rows), '[]'))
        FROM matching
    "#
    );
    let mut value: Value = sqlx::query_scalar(&sql)
        .bind(&identity.branches)
        .bind(query)
        .bind(search.pagination.limit)
        .bind(search.pagination.offset()?)
        .fetch_one(pool)
        .await?;
    search.pagination.annotate(&mut value);
    value["source"] = json!(source);
    Ok(value)
}

async fn inventory(
    pool: &PgPool,
    identity: &Identity,
    inventory: InventoryArgs,
) -> Result<Value, ToolError> {
    authorize_branch(identity, &inventory.branch_id)?;
    if inventory.product.as_ref().is_some_and(|code| {
        code.is_empty()
            || code.len() > 24
            || !code.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
    }) {
        return Err(INVALID);
    }
    let mut value: Value = sqlx::query_scalar(r#"
        WITH matching AS (SELECT * FROM api.inventory WHERE branch_id=$1 AND ($2::text IS NULL OR product_code=$2)),
             rows AS (SELECT * FROM matching ORDER BY product_code LIMIT 200)
        SELECT jsonb_build_object('count', count(*),
            'items', coalesce((SELECT jsonb_agg(to_jsonb(rows) ORDER BY product_code) FROM rows), '[]'))
        FROM matching
    "#).bind(inventory.branch_id).bind(inventory.product).fetch_one(pool).await?;
    value["source"] = json!("SB2");
    Ok(value)
}
