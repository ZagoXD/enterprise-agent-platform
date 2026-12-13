use std::sync::LazyLock;

use serde_json::{Map, Value, json};

static CATALOG: LazyLock<Vec<Value>> = LazyLock::new(build_catalog);

pub fn catalog() -> Vec<Value> {
    CATALOG.clone()
}

pub(crate) fn known(name: &str) -> bool {
    CATALOG
        .iter()
        .any(|tool| tool["name"].as_str() == Some(name))
}

fn build_catalog() -> Vec<Value> {
    [
        (
            "list_branches",
            "Lista as filiais que a sessão pode consultar.",
            vec![],
            vec![],
            "",
        ),
        (
            "count_invoices",
            "Conta cabeçalhos de notas emitidas, excluindo canceladas e apagadas.",
            date_fields(),
            vec![],
            "SF2",
        ),
        (
            "list_invoices",
            "Lista as notas emitidas no período, com totais em centavos.",
            date_fields(),
            page_fields(),
            "SF2",
        ),
        (
            "invoice_summary",
            "Agrega quantidade e valor em centavos das notas válidas e informa a quantidade de canceladas separadamente, pela data de emissão.",
            date_fields(),
            vec![(
                "group_by",
                json!({"type":"string","enum":["day","branch"],"default":"day"}),
            )],
            "SF2",
        ),
        (
            "search_customers",
            "Busca por nome ou código de clientes nas filiais autorizadas.",
            search_fields(),
            page_fields(),
            "SA1",
        ),
        (
            "search_products",
            "Busca por nome ou código de produtos nas filiais autorizadas.",
            search_fields(),
            page_fields(),
            "SB1",
        ),
        (
            "list_purchase_orders",
            "Lista os itens dos pedidos de compras no período.",
            date_fields(),
            page_fields(),
            "SC7",
        ),
        (
            "get_inventory_summary",
            "Consulta saldos de estoque agregados por produto.",
            vec![branch_field()],
            vec![(
                "product",
                json!({"type":"string","minLength":1,"maxLength":24}),
            )],
            "SB2",
        ),
    ]
    .into_iter()
    .map(|(name, description, required, optional, source)| {
        let keys: Vec<_> = required.iter().map(|(key, _)| key).collect();
        let properties: Map<String, Value> = required
            .iter()
            .chain(&optional)
            .map(|(key, schema)| (key.to_string(), schema.clone()))
            .collect();
        json!({
            "name": name,
            "description": description,
            "inputSchema": {
                "type": "object", "properties": properties,
                "required": keys, "additionalProperties": false,
            },
            "outputSchema": output(name, source),
            "annotations": { "readOnlyHint": true, "openWorldHint": false },
        })
    })
    .chain(crate::analytics::tools())
    .collect()
}

fn date_fields() -> Vec<(&'static str, Value)> {
    vec![
        branch_field(),
        ("date_from", json!({"type":"string","format":"date"})),
        ("date_to", json!({"type":"string","format":"date"})),
    ]
}

fn branch_field() -> (&'static str, Value) {
    (
        "branch_id",
        json!({"type":"string","enum":["01","02","03"]}),
    )
}

fn search_fields() -> Vec<(&'static str, Value)> {
    vec![(
        "query",
        json!({"type":"string","minLength":1,"maxLength":100}),
    )]
}

fn page_fields() -> Vec<(&'static str, Value)> {
    vec![
        (
            "page",
            json!({"type":"integer","minimum":1,"maximum":1000,"default":1}),
        ),
        (
            "limit",
            json!({"type":"integer","minimum":1,"maximum":100,"default":20}),
        ),
    ]
}

fn output(name: &str, source: &str) -> Value {
    let string = json!({"type":"string"});
    let integer = json!({"type":"integer"});
    let fields = |names: &[&str]| {
        names
            .iter()
            .map(|name| ((*name).to_string(), string.clone()))
            .collect::<Map<_, _>>()
    };
    let rows = |names: &[&str], number_fields: &[&str]| {
        let mut properties = fields(names);
        properties.extend(
            number_fields
                .iter()
                .map(|name| ((*name).into(), integer.clone())),
        );
        json!({"type":"array","items":{"type":"object","properties":properties}})
    };
    let mut properties = match name {
        "list_branches" => json!({"items":rows(&["id","name"], &[])}),
        "count_invoices" => json!({"count":integer}),
        "list_invoices" => {
            json!({"count":integer,"total_cents":integer,"items":rows(&["branch_id","document","series","issued_on","customer_code","customer_name"], &["total_cents"])})
        }
        "invoice_summary" => {
            json!({"count":integer,"total_cents":integer,"cancelled_count":integer,"series":rows(&["key"], &["count", "total_cents"])})
        }
        "list_purchase_orders" => {
            json!({"count":integer,"items":rows(&["branch_id","order_number","ordered_on","supplier_code","supplier_name","product_code","quantity"], &["item","total_cents"])})
        }
        "get_inventory_summary" => {
            json!({"count":integer,"items":rows(&["branch_id","product_code","product_name","quantity"], &[])})
        }
        _ => json!({"count":integer,"items":rows(&["branch_id","code","name"], &[])}),
    };
    properties["as_of"] = json!({"type":"string","format":"date-time"});
    if !source.is_empty() {
        properties["source"] = json!({"const":source});
    }
    if matches!(
        name,
        "count_invoices" | "list_invoices" | "invoice_summary" | "list_purchase_orders"
    ) {
        properties["filters"] =
            json!({"type":"object","properties":fields(&["branch_id","date_from","date_to"])});
        properties["timezone"] = json!({"const":"America/Sao_Paulo"});
    }
    if matches!(
        name,
        "list_invoices" | "search_customers" | "search_products" | "list_purchase_orders"
    ) {
        properties["page"] = integer.clone();
        properties["limit"] = integer;
    }
    let required: Vec<_> = properties
        .as_object()
        .expect("schema properties")
        .keys()
        .collect();
    json!({"type":"object","properties":properties,"required":required,"additionalProperties":false})
}
