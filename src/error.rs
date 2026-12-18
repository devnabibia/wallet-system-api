use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::json;

/// One failed field, shaped like the original `class-validator` output.
#[derive(Debug, Clone)]
pub struct FieldError {
    pub field: String,
    pub messages: Vec<String>,
}

#[derive(Debug)]
pub enum AppError {
    /// An error whose message is safe to show to the client: `{ "message": ... }`.
    Http(StatusCode, String),
    /// Request-body validation failures: `{ "errors": [{ "field", "messages" }] }`.
    Validation(Vec<FieldError>),
    /// Anything unexpected. Logged, never leaked to the client.
    Internal(String),
}

pub type AppResult<T> = Result<T, AppError>;

impl AppError {
    pub fn http(status: u16, message: impl Into<String>) -> Self {
        AppError::Http(StatusCode::from_u16(status).expect("valid status code"), message.into())
    }
    pub fn bad_request(message: impl Into<String>) -> Self {
        Self::http(400, message)
    }
    pub fn unauthorized(message: impl Into<String>) -> Self {
        Self::http(401, message)
    }
    pub fn not_found(message: impl Into<String>) -> Self {
        Self::http(404, message)
    }
    pub fn conflict(message: impl Into<String>) -> Self {
        Self::http(409, message)
    }
    pub fn status(&self) -> StatusCode {
        match self {
            AppError::Http(s, _) => *s,
            AppError::Validation(_) => StatusCode::BAD_REQUEST,
            AppError::Internal(_) => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }
}

impl std::fmt::Display for AppError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AppError::Http(_, m) => write!(f, "{m}"),
            AppError::Validation(_) => write!(f, "validation failed"),
            AppError::Internal(m) => write!(f, "{m}"),
        }
    }
}

impl std::error::Error for AppError {}

impl From<sqlx::Error> for AppError {
    fn from(e: sqlx::Error) -> Self {
        AppError::Internal(format!("database error: {e}"))
    }
}

impl From<reqwest::Error> for AppError {
    fn from(e: reqwest::Error) -> Self {
        AppError::Internal(format!("http client error: {e}"))
    }
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        match self {
            AppError::Http(status, message) => (status, Json(json!({ "message": message }))).into_response(),
            AppError::Validation(errors) => {
                let body: Vec<_> = errors
                    .iter()
                    .map(|e| json!({ "field": e.field, "messages": e.messages }))
                    .collect();
                (StatusCode::BAD_REQUEST, Json(json!({ "errors": body }))).into_response()
            }
            AppError::Internal(detail) => {
                tracing::error!(error = %detail, "internal error");
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(json!({ "message": "internal server error" })),
                )
                    .into_response()
            }
        }
    }
}

/// True when a Postgres error carries the given SQLSTATE.
pub fn has_sqlstate(e: &sqlx::Error, code: &str) -> bool {
    matches!(e, sqlx::Error::Database(db) if db.code().as_deref() == Some(code))
}

pub const UNIQUE_VIOLATION: &str = "23505";
/// serialization_failure / deadlock_detected
pub fn is_retryable_conflict(e: &sqlx::Error) -> bool {
    has_sqlstate(e, "40001") || has_sqlstate(e, "40P01")
}
