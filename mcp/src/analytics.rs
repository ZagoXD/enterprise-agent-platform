use chrono::NaiveDate;
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::PgPool;

use crate::{Identity, mirror, query::ToolError};

pub(crate) const CATALOG: &str = "explore_erp_schema";
pub(crate) const REPORT: &str = "query_erp_mirror";

pub(crate) fn tools() -> [Value; 2] {
    let string = json!({"type":"string"});
    let date = json!({"type":"string","format":"date"});
    let list = |item: Value, max: usize| json!({"type":"array","maxItems":max,"items":item});
    let object = |properties: Value, required: &[&str]| json!({"type":"object","additionalProperties":false,"properties":properties,"required":required});
    let dimension = object(
        json!({"column":string,"alias":string,"grain":{"enum":["none","day","month"],"type":"string"}}),
        &["column", "alias", "grain"],
    );
    let measure = object(
        json!({"operation":{"enum":["count","sum","avg","min","max"],"type":"string"},"column":{"type":["string","null"]},"alias":string}),
        &["operation", "column", "alias"],
    );
    let filter = object(
        json!({"column":string,"operator":{"enum":["eq","ne"],"type":"string"},"value":string}),
        &["column", "operator", "value"],
    );
    let order = object(
        json!({"alias":string,"direction":{"enum":["asc","desc"],"type":"string"}}),
        &["alias", "direction"],
    );
    let query = object(
        json!({"table":string,"dimensions":list(dimension,12),"measures":list(measure,12),
            "filters":list(filter,8),"order_by":list(order,12)}),
        &["table", "dimensions", "measures", "filters", "order_by"],
    );
    let tool = |name, description, input| {
        json!({"name":name,"description":description,"inputSchema":input,
            "annotations":{"readOnlyHint":true,"openWorldHint":false}})
    };
    [
        tool(
            CATALOG,
            "Descobre datasets e suas fontes Protheus, granularidade e data. Sem tabelas retorna o índice. Passe até quatro nomes do índice em tables para ver colunas e tipos antes de consultar.",
            object(json!({"tables":list(string.clone(),4)}), &[]),
        ),
        tool(
            REPORT,
            "Executa consulta analítica somente leitura por dataset com dimensões, agregações e filtros tipados. Use o catálogo para confirmar nomes e datas. Branch_ids ausente usa todas as filiais da sessão. Datasets temporais exigem date_from e date_to. Compare períodos em consultas distintas e verifique truncated antes de concluir.",
            object(
                json!({"query":query,"branch_ids":list(string,24),"date_from":date,"date_to":date,
                    "limit":{"type":"integer","minimum":1,"maximum":50}}),
                &["query"],
            ),
        ),
    ]
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Discover {
    #[serde(default)]
    tables: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Report {
    query: mirror::Query,
    branch_ids: Option<Vec<String>>,
    date_from: Option<NaiveDate>,
    date_to: Option<NaiveDate>,
    limit: Option<u32>,
}

fn invalid() -> ToolError {
    ToolError {
        code: "invalid_arguments",
        message: "Confira os campos, filiais, limites e datas no catálogo do espelho.",
    }
}

impl From<mirror::MirrorError> for ToolError {
    fn from(error: mirror::MirrorError) -> Self {
        let code = match error {
            mirror::MirrorError::Forbidden => "forbidden",
            mirror::MirrorError::Invalid => return invalid(),
            mirror::MirrorError::Unavailable => "unavailable",
            mirror::MirrorError::Timeout => "timeout",
        };
        Self {
            code,
            message: "O espelho não pôde executar a consulta.",
        }
    }
}

pub(crate) async fn call(
    pool: &PgPool,
    identity: &Identity,
    name: &str,
    arguments: Value,
) -> Result<Value, ToolError> {
    if !identity.all_read_tools {
        return Err(mirror::MirrorError::Forbidden.into());
    }
    if name == CATALOG {
        let input: Discover = serde_json::from_value(arguments).map_err(|_| invalid())?;
        if input.tables.len() > 4 {
            return Err(invalid());
        }
        let schema = mirror::schema(pool, &identity.area).await?;
        let all = schema["datasets"].as_array().ok_or_else(invalid)?;
        let mut matching = all.clone();
        if input.tables.is_empty() {
            for dataset in &mut matching {
                if let Some(fields) = dataset.as_object_mut() {
                    fields.remove("columns");
                }
            }
        } else {
            matching.retain(|entry| {
                entry["table"]
                    .as_str()
                    .is_some_and(|table| input.tables.iter().any(|value| value == table))
            });
        }
        return Ok(json!({"source":"Catálogo do espelho BI","datasets":matching}));
    }
    let request: Report = serde_json::from_value(arguments).map_err(|_| invalid())?;
    let mut branches = request
        .branch_ids
        .unwrap_or_else(|| identity.branches.clone());
    if branches.is_empty()
        || branches.len() > 24
        || branches
            .iter()
            .any(|branch| !identity.branches.contains(branch))
    {
        return Err(mirror::MirrorError::Forbidden.into());
    }
    branches.sort_unstable();
    branches.dedup();
    let date_bound = mirror::has_date(&identity.area, &request.query)?;
    let dates = match (request.date_from, request.date_to) {
        (Some(from), Some(to)) if date_bound => (from, to),
        (None, None) if !date_bound => (NaiveDate::MIN, NaiveDate::MIN),
        _ => return Err(invalid()),
    };
    let limit = request.limit.unwrap_or(25);
    if !(1..=50).contains(&limit) {
        return Err(invalid());
    }
    let (rows, source) = mirror::report(
        pool,
        &identity.area,
        &request.query,
        &branches,
        dates,
        limit + 1,
    )
    .await?;
    let available = rows.len();
    let mut bytes = 500;
    let items: Vec<_> = rows
        .into_iter()
        .take(limit as usize)
        .take_while(|row| {
            bytes += row.to_string().len() + 1;
            bytes <= 6000
        })
        .collect();
    Ok(json!({
        "source":source,"database":"espelho_bi","query":request.query,
        "filters":{"branch_ids":branches,"date_from":request.date_from,"date_to":request.date_to},
        "truncated":available>items.len(),"count":items.len(),"items":items
    }))
}
