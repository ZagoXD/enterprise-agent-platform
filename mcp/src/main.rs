use std::env;
use std::time::Duration;

use enterprise_mcp::{McpState, router};
use sqlx::postgres::PgPoolOptions;
use tokio::net::TcpListener;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let url = env::var("ERP_DATABASE_URL")?;
    let secret = env::var("MCP_SECRET")?;
    if secret.len() < 32 {
        return Err("MCP_SECRET precisa de pelo menos 32 bytes".into());
    }
    let pool = PgPoolOptions::new()
        .max_connections(8)
        .acquire_timeout(Duration::from_secs(3))
        .connect(&url)
        .await
        .map_err(|_| "Não foi possível conectar ao ERP de demonstração")?;
    let addr = env::var("MCP_BIND").unwrap_or_else(|_| "127.0.0.1:8090".into());
    let listener = TcpListener::bind(&addr).await?;
    axum::serve(listener, router(McpState::new(pool, secret))).await?;
    Ok(())
}
