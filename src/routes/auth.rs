use axum::extract::State;
use axum::http::StatusCode;
use axum::Json;
use serde_json::Value;

use super::JsonBody;
use crate::error::AppResult;
use crate::services::auth::AuthService;
use crate::state::AppState;
use crate::validation::{LoginDto, RefreshTokenDto, RegisterDto};

fn service(state: &AppState) -> AuthService {
    AuthService::new(state.pool.clone(), state.jwt.clone())
}

pub async fn login(State(state): State<AppState>, JsonBody(body): JsonBody) -> AppResult<Json<Value>> {
    Ok(Json(service(&state).login(LoginDto::parse(body)?).await?))
}

pub async fn register(State(state): State<AppState>, JsonBody(body): JsonBody) -> AppResult<(StatusCode, Json<Value>)> {
    Ok((
        StatusCode::CREATED,
        Json(service(&state).register(RegisterDto::parse(body)?).await?),
    ))
}

pub async fn refresh_token(State(state): State<AppState>, JsonBody(body): JsonBody) -> AppResult<Json<Value>> {
    Ok(Json(
        service(&state).refresh_token(RefreshTokenDto::parse(body)?).await?,
    ))
}
