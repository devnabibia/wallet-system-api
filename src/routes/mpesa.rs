use std::collections::HashMap;

use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::Json;
use serde_json::{json, Value};

use super::{AuthUser, JsonBody};
use crate::error::{AppError, AppResult};
use crate::mpesa::MpesaService;
use crate::state::AppState;
use crate::validation::StkPushDto;

fn service(state: &AppState) -> MpesaService {
    MpesaService::new(state.pool.clone(), state.config.clone(), state.http.clone())
}

pub async fn initiate(
    State(s): State<AppState>,
    AuthUser(user): AuthUser,
    JsonBody(body): JsonBody,
) -> AppResult<(StatusCode, Json<Value>)> {
    let dto = StkPushDto::parse(body)?;
    Ok((
        StatusCode::ACCEPTED,
        Json(service(&s).initiate(user, &dto.phone_number, dto.amount).await?),
    ))
}

/// The raw body is parsed only after the URL token has been checked, so an
/// unauthenticated caller learns nothing about how bodies are parsed.
pub async fn callback(
    State(s): State<AppState>,
    Query(q): Query<HashMap<String, String>>,
    body: Bytes,
) -> AppResult<Json<Value>> {
    let svc = service(&s);
    // Authenticate with an empty callback first so a bad token never reaches parsing.
    let parsed: Value = if body.iter().all(u8::is_ascii_whitespace) {
        json!({})
    } else {
        match serde_json::from_slice(&body) {
            Ok(v) => v,
            Err(_) => {
                // A wrong token must still answer 401 (or 503 if unconfigured), not 400.
                return match svc.callback(q.get("token").map(String::as_str), &json!({})).await {
                    Err(e) if e.status() != StatusCode::BAD_REQUEST => Err(e),
                    _ => Err(AppError::bad_request("invalid request body")),
                };
            }
        }
    };
    Ok(Json(svc.callback(q.get("token").map(String::as_str), &parsed).await?))
}

pub async fn status(
    State(s): State<AppState>,
    AuthUser(user): AuthUser,
    Path(reference): Path<String>,
) -> AppResult<Json<Value>> {
    Ok(Json(service(&s).status(user, &reference).await?))
}
