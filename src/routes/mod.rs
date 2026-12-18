use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, FromRequest, FromRequestParts, Request, State};
use axum::http::header::AUTHORIZATION;
use axum::http::request::Parts;
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{json, Value};
use tower::Layer;
use tower_http::normalize_path::{NormalizePath, NormalizePathLayer};
use uuid::Uuid;

use crate::error::AppError;
use crate::rate_limit::{self, RateLimiter};
use crate::state::AppState;

mod auth;
mod mpesa;
mod wallet;

const WINDOW: Duration = Duration::from_secs(15 * 60);

/// The authenticated user, placed in request extensions by [`require_auth`].
#[derive(Clone, Copy)]
pub struct AuthUser(pub Uuid);

#[async_trait::async_trait]
impl<S: Send + Sync> FromRequestParts<S> for AuthUser {
    type Rejection = AppError;
    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, Self::Rejection> {
        parts
            .extensions
            .get::<AuthUser>()
            .copied()
            .ok_or_else(|| AppError::unauthorized("valid bearer token is required"))
    }
}

/// A JSON request body of any shape. Empty bodies become `{}` so DTO validation
/// (not the parser) reports what is missing.
pub struct JsonBody(pub Value);

#[async_trait::async_trait]
impl<S: Send + Sync> FromRequest<S> for JsonBody {
    type Rejection = AppError;
    async fn from_request(req: Request, state: &S) -> Result<Self, Self::Rejection> {
        let bytes = Bytes::from_request(req, state).await.map_err(|e| {
            if e.status() == axum::http::StatusCode::PAYLOAD_TOO_LARGE {
                AppError::http(413, "request body too large")
            } else {
                AppError::bad_request("invalid request body")
            }
        })?;
        if bytes.iter().all(u8::is_ascii_whitespace) {
            return Ok(JsonBody(json!({})));
        }
        serde_json::from_slice(&bytes)
            .map(JsonBody)
            .map_err(|_| AppError::bad_request("invalid request body"))
    }
}

async fn require_auth(State(state): State<AppState>, mut req: Request, next: Next) -> Result<Response, AppError> {
    let header = req
        .headers()
        .get(AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let mut parts = header.split(' ');
    let (scheme, token) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
    if scheme != "Bearer" || token.is_empty() {
        return Err(AppError::unauthorized("valid bearer token is required"));
    }
    let id = state
        .jwt
        .verify_access(token)
        .ok_or_else(|| AppError::unauthorized("invalid or expired access token"))?;
    req.extensions_mut().insert(AuthUser(id));
    Ok(next.run(req).await)
}

/// Access log without query strings (the Daraja callback URL carries a secret).
async fn access_log(req: Request, next: Next) -> Response {
    let (method, path, start) = (req.method().clone(), req.uri().path().to_string(), Instant::now());
    let res = next.run(req).await;
    tracing::info!(
        "{method} {path} {} - {} ms",
        res.status().as_u16(),
        start.elapsed().as_millis()
    );
    res
}

async fn health() -> Json<Value> {
    Json(json!({ "status": "ok", "service": "wallet-system-api" }))
}

async fn ready(State(state): State<AppState>) -> Response {
    match sqlx::query("SELECT 1").execute(&state.pool).await {
        Ok(_) => Json(json!({ "status": "ready", "database": "connected" })).into_response(),
        Err(_) => (
            axum::http::StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "status": "not_ready", "database": "unavailable" })),
        )
            .into_response(),
    }
}

async fn not_found() -> AppError {
    AppError::not_found("not found")
}

pub fn router(state: AppState) -> Router {
    let trust = state.config.trust_proxy;
    let limiter = |limit, msg| RateLimiter::new(limit, WINDOW, msg, trust);
    let layer = |l: Arc<RateLimiter>| middleware::from_fn_with_state(l, rate_limit::limit);

    let global = limiter(100, "Too many requests, please try again later.");
    let auth_limiter = limiter(10, "Too many authentication attempts. Please try again later.");
    let stk_limiter = limiter(5, "Too many M-Pesa payment requests. Please try again later.");
    let mutation_limiter = limiter(20, "Too many wallet operations. Please try again later.");

    let public = Router::new()
        .route("/auth/login", post(auth::login))
        .route("/auth/register", post(auth::register))
        .route("/auth/refresh-token", post(auth::refresh_token))
        .layer(layer(auth_limiter))
        // Safaricom calls this without a bearer token; the URL token is the credential.
        .route("/mpesa/callback", post(mpesa::callback));

    let mutations = Router::new()
        .route("/wallet/deposit", post(wallet::deposit))
        .route("/wallet/withdraw", post(wallet::withdraw))
        .route("/wallet/transfer", post(wallet::transfer))
        .layer(layer(mutation_limiter));

    let stk = Router::new()
        .route("/mpesa/stk-push", post(mpesa::initiate))
        .layer(layer(stk_limiter));

    let protected = Router::new()
        .route(
            "/wallet",
            post(wallet::create)
                .get(wallet::get)
                .patch(wallet::update)
                .delete(wallet::delete),
        )
        .route("/wallet/transactions", get(wallet::transactions))
        .route("/mpesa/payments/:reference", get(mpesa::status))
        .merge(mutations)
        .merge(stk)
        .layer(middleware::from_fn_with_state(state.clone(), require_auth));

    let api = public.merge(protected).layer(layer(global));

    Router::new()
        .route("/health", get(health))
        .route("/ready", get(ready))
        .nest("/api", api)
        .fallback(not_found)
        .layer(DefaultBodyLimit::max(1024 * 1024))
        .layer(middleware::from_fn(access_log))
        .with_state(state)
}

/// The full application. Trailing slashes are optional (`/api/wallet/` and
/// `/api/wallet` are the same route), as they were under Express.
pub fn app(state: AppState) -> NormalizePath<Router> {
    NormalizePathLayer::trim_trailing_slash().layer(router(state))
}
