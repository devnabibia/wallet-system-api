use serde_json::{json, Value};
use sqlx::PgPool;
use uuid::Uuid;

use crate::error::{has_sqlstate, AppError, AppResult, UNIQUE_VIOLATION};
use crate::security::{hash_secret, verify_secret, Jwt};
use crate::validation::{LoginDto, RefreshTokenDto, RegisterDto};

#[derive(Clone)]
pub struct AuthService {
    pool: PgPool,
    jwt: Jwt,
}

impl AuthService {
    pub fn new(pool: PgPool, jwt: Jwt) -> Self {
        Self { pool, jwt }
    }

    pub async fn login(&self, dto: LoginDto) -> AppResult<Value> {
        let email = dto.email.trim().to_lowercase();
        let user: Option<(Uuid, String)> = sqlx::query_as("SELECT id, password FROM users WHERE email = $1 LIMIT 1")
            .bind(&email)
            .fetch_optional(&self.pool)
            .await?;
        let invalid = || AppError::unauthorized("invalid credentials");
        let (id, hash) = user.ok_or_else(invalid)?;
        if !verify_secret(&hash, &dto.password).await? {
            return Err(invalid());
        }
        Ok(json!({ "tokens": self.jwt.tokens(id)? }))
    }

    pub async fn register(&self, dto: RegisterDto) -> AppResult<Value> {
        let email = dto.email.trim().to_lowercase();
        let password = hash_secret(&dto.password).await?;
        let id = Uuid::new_v4();
        let inserted = sqlx::query(
            r#"INSERT INTO users (id, "createdAt", "updatedAt", "firstName", "lastName", email, password)
               VALUES ($1, timezone('UTC', now()), timezone('UTC', now()), $2, $3, $4, $5)"#,
        )
        .bind(id)
        .bind(&dto.first_name)
        .bind(&dto.last_name)
        .bind(&email)
        .bind(&password)
        .execute(&self.pool)
        .await;
        match inserted {
            Ok(_) => Ok(json!({ "tokens": self.jwt.tokens(id)? })),
            Err(e) if has_sqlstate(&e, UNIQUE_VIOLATION) => Err(AppError::http(406, "user already exists")),
            Err(e) => Err(e.into()),
        }
    }

    pub async fn refresh_token(&self, dto: RefreshTokenDto) -> AppResult<Value> {
        let id = self
            .jwt
            .verify_refresh(&dto.token)
            .ok_or_else(|| AppError::unauthorized("invalid refresh token"))?;
        let exists: Option<Uuid> = sqlx::query_scalar("SELECT id FROM users WHERE id = $1")
            .bind(id)
            .fetch_optional(&self.pool)
            .await?;
        if exists.is_none() {
            return Err(AppError::unauthorized("account no longer exists"));
        }
        Ok(json!({ "tokens": self.jwt.tokens(id)? }))
    }
}
