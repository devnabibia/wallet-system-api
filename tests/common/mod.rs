#![allow(dead_code)]
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::body::Body;
use axum::extract::State;
use axum::http::{header, Method, Request, StatusCode};
use axum::routing::{get, post};
use axum::{Json, Router};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use sqlx::PgPool;
use tower::ServiceExt;
use wallet_system_api::config::{Config, JwtConfig, MpesaConfig};
use wallet_system_api::routes;
use wallet_system_api::state::AppState;

pub const CALLBACK_TOKEN: &str = "callback-secret-token";

/// Scriptable stand-in for Safaricom Daraja.
#[derive(Clone)]
pub struct Mock {
    pub oauth_ok: bool,
    pub push: &'static str,  // "ok" | "reject" | "garbage"
    pub query: &'static str, // "success" | "cancelled" | "error" | "pending"
    pub query_calls: u32,
}

pub type SharedMock = Arc<Mutex<Mock>>;

pub async fn start_mock() -> (String, SharedMock) {
    let mock = Arc::new(Mutex::new(Mock {
        oauth_ok: true,
        push: "ok",
        query: "success",
        query_calls: 0,
    }));
    async fn oauth(State(m): State<SharedMock>) -> (StatusCode, Json<Value>) {
        if m.lock().unwrap().oauth_ok {
            (
                StatusCode::OK,
                Json(json!({ "access_token": "tok", "expires_in": "3599" })),
            )
        } else {
            (
                StatusCode::UNAUTHORIZED,
                Json(json!({ "errorMessage": "bad credentials" })),
            )
        }
    }
    async fn push(State(m): State<SharedMock>) -> (StatusCode, String) {
        match m.lock().unwrap().push {
            "ok" => (
                StatusCode::OK,
                json!({ "MerchantRequestID": "mr-1", "CheckoutRequestID": "ws_CO_1", "ResponseCode": "0", "ResponseDescription": "Success. Request accepted for processing" }).to_string(),
            ),
            "reject" => (StatusCode::BAD_REQUEST, json!({ "errorMessage": "Bad Request - Invalid PhoneNumber" }).to_string()),
            _ => (StatusCode::OK, "<html>gateway hiccup</html>".to_string()),
        }
    }
    async fn query(State(m): State<SharedMock>) -> (StatusCode, Json<Value>) {
        let mut g = m.lock().unwrap();
        g.query_calls += 1;
        let base = json!({ "ResponseCode": "0", "CheckoutRequestID": "ws_CO_1" });
        match g.query {
            "success" => (
                StatusCode::OK,
                Json(
                    json!({ "ResponseCode": "0", "CheckoutRequestID": "ws_CO_1", "ResultCode": "0", "ResultDesc": "ok" }),
                ),
            ),
            "cancelled" => (
                StatusCode::OK,
                Json(
                    json!({ "ResponseCode": "0", "CheckoutRequestID": "ws_CO_1", "ResultCode": "1032", "ResultDesc": "Request cancelled by user" }),
                ),
            ),
            "pending" => (StatusCode::OK, Json(base)),
            _ => (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "errorMessage": "upstream down" })),
            ),
        }
    }
    let router = Router::new()
        .route("/oauth/v1/generate", get(oauth))
        .route("/mpesa/stkpush/v1/processrequest", post(push))
        .route("/mpesa/stkpushquery/v1/query", post(query))
        .with_state(mock.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    (format!("http://{addr}"), mock)
}

pub fn config(mpesa_base: Option<&str>, manual_deposits: bool) -> Config {
    Config {
        port: 0,
        production: false,
        database_url: String::new(),
        jwt: JwtConfig {
            access_key: "a".repeat(40),
            access_expiry: Duration::from_secs(600),
            refresh_key: "r".repeat(40),
            refresh_expiry: Duration::from_secs(86_400),
            issuer: "wallet-tests".into(),
        },
        allow_manual_deposits: manual_deposits,
        mpesa: mpesa_base.map(|b| MpesaConfig {
            base_url: b.to_string(),
            consumer_key: "key".into(),
            consumer_secret: "secret".into(),
            shortcode: "174379".into(),
            passkey: "passkey".into(),
            callback_url: "https://example.test/api/mpesa/callback".into(),
            callback_token: CALLBACK_TOKEN.into(),
        }),
        mpesa_reconcile_batch_size: 100,
        trust_proxy: false,
        run_migrations: false,
    }
}

pub type App = tower_http::normalize_path::NormalizePath<Router>;

pub fn app(pool: PgPool, cfg: Config) -> App {
    routes::app(AppState::new(pool, cfg))
}

pub async fn call(
    app: &App,
    method: Method,
    uri: &str,
    token: Option<&str>,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut req = Request::builder().method(method).uri(uri);
    if let Some(t) = token {
        req = req.header(header::AUTHORIZATION, format!("Bearer {t}"));
    }
    let req = match body {
        Some(b) => req
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(b.to_string()))
            .unwrap(),
        None => req.body(Body::empty()).unwrap(),
    };
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let value = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap_or(Value::Null)
    };
    (status, value)
}

pub async fn register(app: &App, email: &str) -> String {
    let (status, body) = call(
        app,
        Method::POST,
        "/api/auth/register",
        None,
        Some(json!({ "email": email, "password": "Passw0rd!" })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    body["tokens"]["access"].as_str().unwrap().to_string()
}

pub async fn create_wallet(app: &App, token: &str, passphrase: &str) -> String {
    let (status, body) = call(
        app,
        Method::POST,
        "/api/wallet",
        Some(token),
        Some(json!({ "passphrase": passphrase })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    body["address"].as_str().unwrap().to_string()
}

pub fn callback_body(checkout: &str, amount: Value, receipt: &str) -> Value {
    json!({ "Body": { "stkCallback": {
        "MerchantRequestID": "mr-1", "CheckoutRequestID": checkout, "ResultCode": 0, "ResultDesc": "The service request is processed successfully.",
        "CallbackMetadata": { "Item": [
            { "Name": "Amount", "Value": amount },
            { "Name": "MpesaReceiptNumber", "Value": receipt },
            { "Name": "PhoneNumber", "Value": 254712345678u64 }
        ] }
    } } })
}
