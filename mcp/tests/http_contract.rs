use chrono::{DateTime, Utc};
use enterprise_mcp::{Identity, McpState, issue_token, router};
use reqwest::{Client, StatusCode};
use serde_json::{Value, json};
use sqlx::PgPool;
use tokio::net::TcpListener;

const SECRET: &str = "integration-test-secret-of-more-than-32-bytes";
const VERSION: &str = "2025-11-25";

struct ClientFixture {
    client: Client,
    url: String,
    time: DateTime<Utc>,
}

impl ClientFixture {
    fn token(&self, area: &str, branches: &[&str]) -> String {
        issue_token(
            SECRET,
            &Identity {
                user_id: "contract-demo-user".into(),
                area: area.into(),
                all_read_tools: false,
                branches: branches
                    .iter()
                    .map(|branch| (*branch).to_string())
                    .collect(),
                exp: self.time.timestamp() + 60,
            },
        )
    }

    fn request(&self, token: &str, body: Value) -> reqwest::RequestBuilder {
        self.client
            .post(&self.url)
            .header("Accept", "application/json, text/event-stream")
            .header("MCP-Protocol-Version", VERSION)
            .bearer_auth(token)
            .json(&body)
    }

    async fn rpc(&self, token: &str, method: &str, params: Value) -> Value {
        let body = json!({"jsonrpc":"2.0","id":1,"method":method,"params":params});
        let response = self.request(token, body).send().await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let data: Value = response.json().await.unwrap();
        assert_eq!(data["jsonrpc"], "2.0");
        assert_eq!(data["id"], 1);
        assert!(data["error"].is_null(), "{data}");
        data["result"].clone()
    }

    async fn tool(&self, token: &str, name: &str, arguments: Value) -> Value {
        self.rpc(
            token,
            "tools/call",
            json!({"name":name,"arguments":arguments}),
        )
        .await
    }
}

#[tokio::test]
#[ignore = "requires MCP_TEST_DATABASE_URL pointing to a seeded ERP fixture as erp_reader"]
async fn streamable_http_tool_calls_match_postgres_fixture_and_enforce_scope() {
    let url = std::env::var("MCP_TEST_DATABASE_URL").expect("MCP_TEST_DATABASE_URL");
    let pool = PgPool::connect(&url).await.unwrap();
    let day = std::env::var("MCP_TEST_REFERENCE_DATE").unwrap_or_else(|_| "2026-12-11".into());
    let time = DateTime::parse_from_rfc3339(&format!("{day}T12:00:00-03:00"))
        .unwrap()
        .to_utc();
    let state = McpState::with_clock(pool.clone(), SECRET.to_string(), move || time);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/mcp", listener.local_addr().unwrap());
    let server = tokio::spawn(async move { axum::serve(listener, router(state)).await.unwrap() });
    let client = ClientFixture {
        client: Client::new(),
        url,
        time,
    };
    let sales = client.token("comercial", &["01"]);
    let procurement = client.token("compras", &["02"]);
    let it = client.token("ti", &["01", "02", "03"]);
    let hr = client.token("rh", &["01"]);
    let params = |branch: &str| json!({"branch_id":branch,"date_from":day,"date_to":day});

    let handshake = client.rpc(&sales, "initialize", json!({"protocolVersion":VERSION,"capabilities":{},"clientInfo":{"name":"integration-test","version":"1"}})).await;
    assert_eq!(handshake["protocolVersion"], VERSION);
    let initialized = client
        .request(
            &sales,
            json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
        )
        .send()
        .await
        .unwrap();
    assert_eq!(initialized.status(), StatusCode::ACCEPTED);
    let list = client.rpc(&it, "tools/list", json!({})).await;
    assert_eq!(list["tools"].as_array().unwrap().len(), 8);
    let restricted = client.rpc(&hr, "tools/list", json!({})).await;
    assert_eq!(restricted["tools"].as_array().unwrap().len(), 1);

    let analyst = issue_token(
        SECRET,
        &Identity {
            user_id: "contract-keyuser".into(),
            area: "financeiro".into(),
            all_read_tools: true,
            branches: vec!["01".into(), "02".into()],
            exp: time.timestamp() + 60,
        },
    );
    let catalog = client
        .tool(
            &analyst,
            "explore_erp_schema",
            json!({"tables":["sales_items","receivables","cash_movements"]}),
        )
        .await;
    let datasets = catalog["structuredContent"]["datasets"].as_array().unwrap();
    assert_eq!(datasets.len(), 3);
    assert!(datasets.iter().all(|dataset| dataset["columns"].is_array()));
    let report = json!({
        "query":{"table":"sales_items","dimensions":[{"column":"branch_id","alias":"branch","grain":"none"}],
          "measures":[{"column":"revenue_cents","operation":"sum","alias":"revenue_cents"}],
          "filters":[],"order_by":[]},
        "branch_ids":["01"],"date_from":day,"date_to":day
    });
    let report_answer = client
        .tool(&analyst, "query_erp_mirror", report.clone())
        .await;
    let expected_report: i64 = sqlx::query_scalar("SELECT sum(total_cents)::bigint FROM api.invoices WHERE branch_id='01' AND issued_on=$1::text::date")
        .bind(&day).fetch_one(&pool).await.unwrap();
    assert_eq!(report_answer["isError"], false);
    assert_eq!(
        report_answer["structuredContent"]["items"][0]["revenue_cents"],
        expected_report
    );
    assert_eq!(report_answer["structuredContent"]["truncated"], false);
    let mut denied = report.clone();
    denied["branch_ids"] = json!(["03"]);
    for (token, params) in [(&analyst, denied), (&hr, report.clone())] {
        let error = client.tool(token, "query_erp_mirror", params).await;
        assert_eq!(error["structuredContent"]["code"], "forbidden");
    }
    let mut limited = report;
    limited["branch_ids"] = json!(["02", "01"]);
    limited["limit"] = json!(1);
    let limited = client.tool(&analyst, "query_erp_mirror", limited).await;
    assert_eq!(limited["structuredContent"]["truncated"], true);
    assert_eq!(
        limited["structuredContent"]["items"]
            .as_array()
            .unwrap()
            .len(),
        1
    );

    let branches = client.tool(&sales, "list_branches", json!({})).await;
    assert_eq!(
        branches["structuredContent"]["items"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(branches["structuredContent"]["items"][0]["id"], "01");
    let original = client.tool(&sales, "count_invoices", params("01")).await;
    assert_eq!(original["isError"], false);
    assert_eq!(original["structuredContent"]["count"], 15);
    assert_eq!(
        original["structuredContent"]["timezone"],
        "America/Sao_Paulo"
    );
    assert_eq!(original["structuredContent"]["as_of"], time.to_rfc3339());
    let summary = client.tool(&sales, "invoice_summary", params("01")).await;
    assert_eq!(summary["structuredContent"]["series"][0]["key"], day);
    assert_eq!(summary["structuredContent"]["series"][0]["count"], 15);
    assert_eq!(summary["structuredContent"]["cancelled_count"], 2);
    let other_branch = client.tool(&sales, "invoice_summary", params("02")).await;
    assert_eq!(other_branch["isError"], true);
    let expected_cents: i64 = sqlx::query_scalar("SELECT sum(total_cents)::bigint FROM api.invoices WHERE branch_id='01' AND issued_on=$1::text::date")
        .bind(&day).fetch_one(&pool).await.unwrap();
    assert_eq!(summary["structuredContent"]["total_cents"], expected_cents);
    let mut paginated = params("01");
    paginated["limit"] = json!(4);
    paginated["page"] = json!(2);
    let invoices = client.tool(&sales, "list_invoices", paginated).await;
    assert_eq!(
        invoices["structuredContent"]["items"]
            .as_array()
            .unwrap()
            .len(),
        4
    );
    assert_eq!(invoices["structuredContent"]["page"], 2);
    assert_eq!(invoices["structuredContent"]["items"][0]["branch_id"], "01");
    let customers = client
        .tool(&sales, "search_customers", json!({"query":"C0001"}))
        .await;
    assert_eq!(customers["structuredContent"]["count"], 1);
    assert_eq!(
        customers["structuredContent"]["items"][0]["branch_id"],
        "01"
    );
    let escaped = client
        .tool(&sales, "search_customers", json!({"query":"inc. ' % _"}))
        .await;
    assert_eq!(escaped["structuredContent"]["count"], 0);
    let products = client
        .tool(&procurement, "search_products", json!({"query":"P0001"}))
        .await;
    assert_eq!(products["structuredContent"]["count"], 1);
    let purchases = client
        .tool(&procurement, "list_purchase_orders", params("02"))
        .await;
    assert_eq!(purchases["structuredContent"]["count"], 4);
    assert_eq!(
        purchases["structuredContent"]["items"][0]["branch_id"],
        "02"
    );
    let inventory = client
        .tool(
            &procurement,
            "get_inventory_summary",
            json!({"branch_id":"02","product":"P0001"}),
        )
        .await;
    assert_eq!(
        inventory["structuredContent"]["items"][0]["quantity"],
        "23.00"
    );

    let denied_branch = client.tool(&sales, "count_invoices", params("02")).await;
    let denied_area = client.tool(&hr, "count_invoices", params("01")).await;
    for failure in [denied_branch, denied_area] {
        assert_eq!(failure["isError"], true);
        assert_eq!(failure["structuredContent"]["code"], "forbidden");
    }
    let mut invalid = params("01");
    invalid["user_id"] = json!("ignored-or-invalid");
    let result = client.tool(&sales, "count_invoices", invalid).await;
    assert_eq!(result["structuredContent"]["code"], "invalid_arguments");
    let result = client
        .tool(
            &sales,
            "count_invoices",
            json!({"branch_id":"01","date_from":"2020-01-01","date_to":day}),
        )
        .await;
    assert_eq!(result["structuredContent"]["code"], "invalid_arguments");
    let ping = json!({"jsonrpc":"2.0","id":1,"method":"ping"});
    let unauthorized = client
        .request("invalid-token", ping.clone())
        .send()
        .await
        .unwrap();
    assert_eq!(unauthorized.status(), StatusCode::UNAUTHORIZED);
    let rebinding = client
        .request(&sales, ping)
        .header("Origin", "http://invalid.example")
        .send()
        .await
        .unwrap();
    assert_eq!(rebinding.status(), StatusCode::FORBIDDEN);

    let detail = sqlx::query_scalar::<_, i64>("SELECT count(*) FROM fixture.sd2")
        .fetch_one(&pool)
        .await;
    assert!(detail.is_err(), "reader should not see raw ERP tables");
    let mutation = sqlx::query("UPDATE api.invoices SET total_cents = 0 WHERE false")
        .execute(&pool)
        .await;
    assert!(mutation.is_err(), "reader should not write to ERP views");
    server.abort();
}
