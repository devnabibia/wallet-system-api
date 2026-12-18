pub mod config;
pub mod error;
pub mod mpesa;
pub mod rate_limit;
pub mod routes;
pub mod security;
pub mod services;
pub mod state;
pub mod util;
pub mod validation;

use std::str::FromStr;

use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::PgPool;

/// Embedded at compile time; applied by `RUN_MIGRATIONS` (default on).
pub static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!("./migrations");

/// Connects using a Prisma-style `DATABASE_URL`, including its `?schema=name`
/// parameter (which libpq-style parsers do not understand).
pub async fn connect(database_url: &str) -> Result<PgPool, sqlx::Error> {
    let (base, query) = database_url.split_once('?').unwrap_or((database_url, ""));
    let mut schema = None;
    let kept: Vec<&str> = query
        .split('&')
        .filter(|kv| !kv.is_empty())
        .filter(|kv| match kv.strip_prefix("schema=") {
            Some(s) => {
                schema = Some(s.to_string());
                false
            }
            None => true,
        })
        .collect();
    let url = if kept.is_empty() {
        base.to_string()
    } else {
        format!("{base}?{}", kept.join("&"))
    };
    let mut options = PgConnectOptions::from_str(&url)?;
    if let Some(schema) = schema.filter(|s| !s.is_empty() && s != "public") {
        options = options.options([("search_path", schema.as_str())]);
    }
    PgPoolOptions::new()
        .max_connections(10)
        .acquire_timeout(std::time::Duration::from_secs(10))
        .connect_with(options)
        .await
}

pub fn init_tracing() {
    use tracing_subscriber::EnvFilter;
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")))
        .init();
}
