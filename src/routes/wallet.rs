use std::collections::HashMap;

use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::Json;
use serde_json::Value;

use super::{AuthUser, JsonBody};
use crate::error::AppResult;
use crate::services::wallet::WalletService;
use crate::state::AppState;
use crate::validation::{DepositDto, PassphraseDto, TransferDto, WithdrawDto};

fn service(state: &AppState) -> WalletService {
    WalletService::new(state.pool.clone(), state.config.clone())
}

pub async fn create(
    State(s): State<AppState>,
    AuthUser(user): AuthUser,
    JsonBody(body): JsonBody,
) -> AppResult<(StatusCode, Json<Value>)> {
    let dto = PassphraseDto::parse(body)?;
    Ok((
        StatusCode::CREATED,
        Json(service(&s).create(user, &dto.passphrase).await?),
    ))
}

pub async fn get(State(s): State<AppState>, AuthUser(user): AuthUser) -> AppResult<Json<Value>> {
    Ok(Json(service(&s).get(user).await?))
}

pub async fn update(
    State(s): State<AppState>,
    AuthUser(user): AuthUser,
    JsonBody(body): JsonBody,
) -> AppResult<(StatusCode, Json<Value>)> {
    let dto = PassphraseDto::parse(body)?;
    Ok((
        StatusCode::ACCEPTED,
        Json(service(&s).update_passphrase(user, &dto.passphrase).await?),
    ))
}

pub async fn delete(State(s): State<AppState>, AuthUser(user): AuthUser) -> AppResult<StatusCode> {
    service(&s).delete(user).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn deposit(
    State(s): State<AppState>,
    AuthUser(user): AuthUser,
    JsonBody(body): JsonBody,
) -> AppResult<(StatusCode, Json<Value>)> {
    let dto = DepositDto::parse(body)?;
    Ok((StatusCode::CREATED, Json(service(&s).deposit(user, dto.amount).await?)))
}

pub async fn withdraw(
    State(s): State<AppState>,
    AuthUser(user): AuthUser,
    JsonBody(body): JsonBody,
) -> AppResult<(StatusCode, Json<Value>)> {
    let dto = WithdrawDto::parse(body)?;
    Ok((
        StatusCode::CREATED,
        Json(service(&s).withdraw(user, dto.amount, &dto.passphrase).await?),
    ))
}

pub async fn transfer(
    State(s): State<AppState>,
    AuthUser(user): AuthUser,
    JsonBody(body): JsonBody,
) -> AppResult<(StatusCode, Json<Value>)> {
    let dto = TransferDto::parse(body)?;
    let out = service(&s)
        .transfer(user, &dto.recipient_address, dto.amount, &dto.passphrase)
        .await?;
    Ok((StatusCode::CREATED, Json(out)))
}

pub async fn transactions(
    State(s): State<AppState>,
    AuthUser(user): AuthUser,
    Query(q): Query<HashMap<String, String>>,
) -> AppResult<Json<Value>> {
    Ok(Json(
        service(&s)
            .transactions(
                user,
                q.get("page").map(String::as_str),
                q.get("limit").map(String::as_str),
            )
            .await?,
    ))
}
