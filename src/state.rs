use std::sync::Arc;

use sqlx::PgPool;

use crate::config::Config;
use crate::security::Jwt;

#[derive(Clone)]
pub struct AppState {
    pub pool: PgPool,
    pub config: Arc<Config>,
    pub jwt: Jwt,
    pub http: reqwest::Client,
}

impl AppState {
    pub fn new(pool: PgPool, config: Config) -> Self {
        let http = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(30))
            .build()
            .expect("http client");
        let jwt = Jwt::new(config.jwt.clone());
        Self {
            pool,
            config: Arc::new(config),
            jwt,
            http,
        }
    }
}
