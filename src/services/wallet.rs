use chrono::NaiveDateTime;
use rust_decimal::Decimal;
use serde::Serialize;
use serde_json::{json, Value};
use sqlx::{FromRow, PgExecutor, PgPool, Postgres, Transaction};
use uuid::Uuid;

use crate::config::Config;
use crate::error::{has_sqlstate, is_retryable_conflict, AppError, AppResult, UNIQUE_VIOLATION};
use crate::security::{hash_secret, verify_secret};
use crate::util::{decimal_string, json_number, random_hex_upper, ser_iso};

const NOW: &str = "timezone('UTC', now())";

#[derive(Clone)]
pub struct WalletService {
    pool: PgPool,
    config: std::sync::Arc<Config>,
}

#[derive(FromRow)]
struct WalletRow {
    id: Uuid,
    #[sqlx(rename = "userId")]
    user_id: Uuid,
    address: String,
    passphrase: String,
    #[sqlx(rename = "createdAt")]
    created_at: NaiveDateTime,
    #[sqlx(rename = "updatedAt")]
    updated_at: NaiveDateTime,
}

#[derive(Serialize)]
struct WalletBody {
    id: Uuid,
    #[serde(rename = "createdAt", serialize_with = "ser_iso")]
    created_at: NaiveDateTime,
    #[serde(rename = "updatedAt", serialize_with = "ser_iso")]
    updated_at: NaiveDateTime,
    #[serde(rename = "userId")]
    user_id: Uuid,
    address: String,
}

#[derive(FromRow, Serialize)]
struct TransactionItem {
    id: Uuid,
    #[serde(rename = "createdAt", serialize_with = "ser_iso")]
    #[sqlx(rename = "createdAt")]
    created_at: NaiveDateTime,
    #[serde(serialize_with = "ser_amount")]
    amount: Decimal,
    reference: String,
    #[sqlx(rename = "type")]
    #[serde(rename = "type")]
    kind: String,
    status: String,
}

fn ser_amount<S: serde::Serializer>(d: &Decimal, s: S) -> Result<S::Ok, S::Error> {
    s.serialize_str(&decimal_string(*d))
}

/// Mirrors `Number(query.x || default)` followed by `floor`/clamp.
pub fn page_param(raw: Option<&str>, default: f64, min: f64, max: f64) -> i64 {
    let n = raw
        .and_then(|s| s.trim().parse::<f64>().ok())
        .filter(|n| !n.is_nan() && *n != 0.0)
        .unwrap_or(default);
    n.floor().clamp(min, max) as i64
}

async fn balance_for<'e>(exec: impl PgExecutor<'e>, wallet_id: Uuid) -> Result<Decimal, sqlx::Error> {
    sqlx::query_scalar(
        r#"SELECT COALESCE(SUM(CASE WHEN "type" = 'CREDIT' THEN amount ELSE -amount END), 0)
           FROM transactions WHERE "walletId" = $1 AND status = 'SUCCESSFUL'"#,
    )
    .bind(wallet_id)
    .fetch_one(exec)
    .await
}

async fn insert_entry(
    tx: &mut Transaction<'_, Postgres>,
    wallet_id: Uuid,
    reference: &str,
    amount: Decimal,
    kind: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(&format!(
        r#"INSERT INTO transactions (id, "createdAt", "updatedAt", "walletId", amount, reference, "type", status)
           VALUES ($1, {NOW}, {NOW}, $2, $3, $4, $5::"TransactionType", 'SUCCESSFUL')"#
    ))
    .bind(Uuid::new_v4())
    .bind(wallet_id)
    .bind(amount)
    .bind(reference)
    .bind(kind)
    .execute(&mut **tx)
    .await
    .map(|_| ())
}

impl WalletService {
    pub fn new(pool: PgPool, config: std::sync::Arc<Config>) -> Self {
        Self { pool, config }
    }

    async fn find(&self, user_id: Uuid) -> AppResult<Option<WalletRow>> {
        Ok(sqlx::query_as(
            r#"SELECT id, "userId", address, passphrase, "createdAt", "updatedAt"
               FROM wallets WHERE "userId" = $1 AND "deletedAt" IS NULL LIMIT 1"#,
        )
        .bind(user_id)
        .fetch_optional(&self.pool)
        .await?)
    }

    async fn require(&self, user_id: Uuid, what: &str) -> AppResult<WalletRow> {
        self.find(user_id).await?.ok_or_else(|| AppError::not_found(what))
    }

    /// Serialises all ledger writes for the given wallets (always in id order, so
    /// two opposite transfers cannot deadlock). Returns how many were locked.
    async fn lock_wallets(tx: &mut Transaction<'_, Postgres>, ids: &[Uuid]) -> Result<usize, sqlx::Error> {
        let rows: Vec<Uuid> = sqlx::query_scalar(
            r#"SELECT id FROM wallets WHERE id = ANY($1) AND "deletedAt" IS NULL ORDER BY id FOR UPDATE"#,
        )
        .bind(ids)
        .fetch_all(&mut **tx)
        .await?;
        Ok(rows.len())
    }

    pub async fn create(&self, user_id: Uuid, passphrase: &str) -> AppResult<Value> {
        let hash = hash_secret(passphrase).await?;
        let mut attempts = 0;
        let row = loop {
            attempts += 1;
            let inserted: Result<WalletRow, _> = sqlx::query_as(&format!(
                r#"INSERT INTO wallets (id, "createdAt", "updatedAt", "userId", address, passphrase)
                   VALUES ($1, {NOW}, {NOW}, $2, $3, $4)
                   RETURNING id, "userId", address, passphrase, "createdAt", "updatedAt""#
            ))
            .bind(Uuid::new_v4())
            .bind(user_id)
            .bind(random_hex_upper(5))
            .bind(&hash)
            .fetch_one(&self.pool)
            .await;
            // A collision on the random address is retried with a fresh one; a
            // collision on userId means the user already has a wallet.
            match inserted {
                Err(sqlx::Error::Database(db))
                    if db.code().as_deref() == Some(UNIQUE_VIOLATION)
                        && db.constraint().map_or(false, |c| c.contains("address"))
                        && attempts < 5 =>
                {
                    continue
                }
                other => break other,
            }
        };
        match row {
            Ok(w) => to_json(WalletBody {
                id: w.id,
                created_at: w.created_at,
                updated_at: w.updated_at,
                user_id: w.user_id,
                address: w.address,
            }),
            Err(e) if has_sqlstate(&e, UNIQUE_VIOLATION) => Err(AppError::conflict("wallet already exists")),
            Err(e) if has_sqlstate(&e, "23503") => Err(AppError::not_found("user does not exist")),
            Err(e) => Err(e.into()),
        }
    }

    pub async fn get(&self, user_id: Uuid) -> AppResult<Value> {
        let w = self.require(user_id, "wallet not found").await?;
        let balance = balance_for(&self.pool, w.id).await?;
        let mut body = to_json(WalletBody {
            id: w.id,
            created_at: w.created_at,
            updated_at: w.updated_at,
            user_id: w.user_id,
            address: w.address,
        })?;
        body["balance"] = json_number(balance);
        body["currency"] = json!("KES");
        Ok(body)
    }

    pub async fn update_passphrase(&self, user_id: Uuid, passphrase: &str) -> AppResult<Value> {
        let w = self.require(user_id, "wallet not found").await?;
        let hash = hash_secret(passphrase).await?;
        let updated: NaiveDateTime = sqlx::query_scalar(&format!(
            r#"UPDATE wallets SET passphrase = $2, "updatedAt" = {NOW} WHERE id = $1 RETURNING "updatedAt""#
        ))
        .bind(w.id)
        .bind(hash)
        .fetch_one(&self.pool)
        .await?;
        Ok(json!({ "id": w.id, "updatedAt": crate::util::iso(&updated), "address": w.address }))
    }

    pub async fn delete(&self, user_id: Uuid) -> AppResult<()> {
        let w = self.require(user_id, "wallet not found").await?;
        let mut tx = self.pool.begin().await?;
        if Self::lock_wallets(&mut tx, &[w.id]).await? == 0 {
            return Err(AppError::not_found("wallet not found"));
        }
        if !balance_for(&mut *tx, w.id).await?.is_zero() {
            return Err(AppError::conflict(
                "wallet must have a zero balance before it can be closed",
            ));
        }
        sqlx::query(&format!(
            r#"UPDATE wallets SET "deletedAt" = {NOW}, "updatedAt" = {NOW} WHERE id = $1"#
        ))
        .bind(w.id)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(())
    }

    /// Manual credits exist for local development only. Production deposits come
    /// from the verified M-Pesa callback, never from an untrusted client.
    pub async fn deposit(&self, user_id: Uuid, amount: Decimal) -> AppResult<Value> {
        if !self.config.allow_manual_deposits {
            return Err(AppError::http(
                403,
                "manual deposits are disabled; use a verified payment provider",
            ));
        }
        let w = self.require(user_id, "wallet not found").await?;
        let reference = random_hex_upper(16);
        let mut tx = self.pool.begin().await?;
        insert_entry(&mut tx, w.id, &reference, amount, "CREDIT").await?;
        let balance = balance_for(&mut *tx, w.id).await?;
        tx.commit().await?;
        Ok(json!({ "reference": reference, "balance": json_number(balance) }))
    }

    pub async fn withdraw(&self, user_id: Uuid, amount: Decimal, passphrase: &str) -> AppResult<Value> {
        let w = self.require(user_id, "wallet not found").await?;
        if !verify_secret(&w.passphrase, passphrase).await? {
            return Err(AppError::http(403, "passphrase is incorrect"));
        }
        let reference = random_hex_upper(16);
        let retry = |e: sqlx::Error| {
            if is_retryable_conflict(&e) {
                AppError::conflict("wallet changed during withdrawal; please retry")
            } else {
                e.into()
            }
        };
        let mut tx = self.pool.begin().await.map_err(retry)?;
        if Self::lock_wallets(&mut tx, &[w.id]).await.map_err(retry)? == 0 {
            return Err(AppError::not_found("wallet not found"));
        }
        let available = balance_for(&mut *tx, w.id).await.map_err(retry)?;
        if amount > available {
            return Err(AppError::conflict("insufficient balance"));
        }
        insert_entry(&mut tx, w.id, &reference, amount, "DEBIT")
            .await
            .map_err(retry)?;
        tx.commit().await.map_err(retry)?;
        Ok(json!({ "reference": reference, "balance": json_number(available - amount) }))
    }

    pub async fn transfer(
        &self,
        user_id: Uuid,
        recipient_address: &str,
        amount: Decimal,
        passphrase: &str,
    ) -> AppResult<Value> {
        let sender = self.require(user_id, "sender wallet not found").await?;
        if !verify_secret(&sender.passphrase, passphrase).await? {
            return Err(AppError::http(403, "passphrase is incorrect"));
        }
        let recipient_id: Option<Uuid> =
            sqlx::query_scalar(r#"SELECT id FROM wallets WHERE address = $1 AND "deletedAt" IS NULL LIMIT 1"#)
                .bind(recipient_address)
                .fetch_optional(&self.pool)
                .await?;
        let recipient_id = recipient_id.ok_or_else(|| AppError::not_found("recipient wallet not found"))?;
        if sender.id == recipient_id {
            return Err(AppError::bad_request("cannot transfer to the same wallet"));
        }
        let reference = random_hex_upper(16);
        let retry = |e: sqlx::Error| {
            if is_retryable_conflict(&e) {
                AppError::conflict("wallet changed during transfer; please retry")
            } else {
                e.into()
            }
        };
        let mut tx = self.pool.begin().await.map_err(retry)?;
        if Self::lock_wallets(&mut tx, &[sender.id, recipient_id])
            .await
            .map_err(retry)?
            != 2
        {
            return Err(AppError::not_found("recipient wallet not found"));
        }
        let available = balance_for(&mut *tx, sender.id).await.map_err(retry)?;
        if amount > available {
            return Err(AppError::conflict("insufficient balance"));
        }
        insert_entry(&mut tx, sender.id, &reference, amount, "DEBIT")
            .await
            .map_err(retry)?;
        insert_entry(&mut tx, recipient_id, &reference, amount, "CREDIT")
            .await
            .map_err(retry)?;
        tx.commit().await.map_err(retry)?;
        Ok(json!({
            "reference": reference,
            "amount": json_number(amount),
            "currency": "KES",
            "senderBalance": json_number(available - amount),
            "status": "SUCCESSFUL",
        }))
    }

    pub async fn transactions(&self, user_id: Uuid, page: Option<&str>, limit: Option<&str>) -> AppResult<Value> {
        let w = self.require(user_id, "wallet not found").await?;
        let page = page_param(page, 1.0, 1.0, 1.0e9);
        let limit = page_param(limit, 20.0, 1.0, 100.0);
        let items: Vec<TransactionItem> = sqlx::query_as(
            r#"SELECT id, "createdAt", amount, reference, "type"::text AS "type", status::text AS status
               FROM transactions WHERE "walletId" = $1
               ORDER BY "createdAt" DESC, id DESC LIMIT $2 OFFSET $3"#,
        )
        .bind(w.id)
        .bind(limit)
        .bind((page - 1) * limit)
        .fetch_all(&self.pool)
        .await?;
        let total: i64 = sqlx::query_scalar(r#"SELECT COUNT(*) FROM transactions WHERE "walletId" = $1"#)
            .bind(w.id)
            .fetch_one(&self.pool)
            .await?;
        Ok(json!({
            "items": items,
            "pagination": { "page": page, "limit": limit, "total": total, "pages": (total + limit - 1) / limit },
        }))
    }
}

fn to_json<T: Serialize>(v: T) -> AppResult<Value> {
    serde_json::to_value(v).map_err(|e| AppError::Internal(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::page_param;

    #[test]
    fn query_params_behave_like_the_original() {
        assert_eq!(page_param(None, 1.0, 1.0, 1e9), 1);
        assert_eq!(page_param(Some("3"), 1.0, 1.0, 1e9), 3);
        assert_eq!(page_param(Some("abc"), 1.0, 1.0, 1e9), 1);
        assert_eq!(page_param(Some("0"), 20.0, 1.0, 100.0), 20);
        assert_eq!(page_param(Some("-5"), 20.0, 1.0, 100.0), 1);
        assert_eq!(page_param(Some("500"), 20.0, 1.0, 100.0), 100);
        assert_eq!(page_param(Some("2.9"), 20.0, 1.0, 100.0), 2);
    }
}
