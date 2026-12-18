use std::str::FromStr;

use chrono::{NaiveDateTime, Utc};
use rust_decimal::Decimal;
use serde::Serialize;
use serde_json::{json, Value};
use sqlx::{FromRow, PgPool};
use subtle::ConstantTimeEq;
use uuid::Uuid;

use super::helpers::{build_daraja_password, daraja_timestamp, normalize_kenyan_phone};
use crate::config::{Config, MpesaConfig};
use crate::error::{has_sqlstate, AppError, AppResult, UNIQUE_VIOLATION};
use crate::util::{json_number, random_hex_upper, ser_iso};

const NOW: &str = "timezone('UTC', now())";

#[derive(Clone)]
pub struct MpesaService {
    pool: PgPool,
    config: std::sync::Arc<Config>,
    http: reqwest::Client,
}

#[derive(Debug, Default, Serialize)]
pub struct ReconcileSummary {
    pub checked: u32,
    pub failed: u32,
    #[serde(rename = "needsReview")]
    pub needs_review: u32,
    #[serde(rename = "stillPending")]
    pub still_pending: u32,
    pub errors: u32,
}

/// Outcome of a verified Daraja STK Push Query.
struct StkQuery {
    result_code: Option<String>,
    result_desc: Option<String>,
}

#[derive(FromRow)]
struct PaymentRow {
    id: Uuid,
    #[sqlx(rename = "walletId")]
    wallet_id: Uuid,
    reference: String,
    amount: Decimal,
    status: String,
}

#[derive(FromRow)]
struct StatusRow {
    reference: String,
    amount: Decimal,
    #[sqlx(rename = "phoneNumber")]
    phone_number: String,
    status: String,
    #[sqlx(rename = "mpesaReceiptNumber")]
    receipt: Option<String>,
    #[sqlx(rename = "resultDescription")]
    description: Option<String>,
    #[sqlx(rename = "createdAt")]
    created_at: NaiveDateTime,
}

#[derive(Serialize)]
struct StatusBody {
    reference: String,
    amount: Value,
    #[serde(rename = "phoneNumber")]
    phone_number: String,
    status: String,
    #[serde(rename = "mpesaReceiptNumber")]
    receipt: Option<String>,
    #[serde(rename = "resultDescription")]
    description: Option<String>,
    #[serde(rename = "createdAt", serialize_with = "ser_iso")]
    created_at: NaiveDateTime,
    currency: &'static str,
}

fn ack(desc: &str) -> Value {
    json!({ "ResultCode": 0, "ResultDesc": desc })
}

fn truncate(s: &str, max: usize) -> String {
    s.chars().take(max).collect()
}

/// Daraja sends `ResultCode` as either a string or a number.
fn code_string(v: Option<&Value>) -> Option<String> {
    match v {
        Some(Value::String(s)) => Some(s.clone()),
        Some(Value::Number(n)) => Some(n.to_string()),
        _ => None,
    }
}

fn value_to_decimal(v: &Value) -> Option<Decimal> {
    match v {
        Value::Number(n) => Decimal::from_str(&n.to_string())
            .ok()
            .or_else(|| Decimal::from_scientific(&n.to_string()).ok()),
        Value::String(s) => Decimal::from_str(s.trim()).ok(),
        _ => None,
    }
}

impl MpesaService {
    pub fn new(pool: PgPool, config: std::sync::Arc<Config>, http: reqwest::Client) -> Self {
        Self { pool, config, http }
    }

    fn cfg(&self) -> AppResult<&MpesaConfig> {
        self.config
            .mpesa
            .as_ref()
            .ok_or_else(|| AppError::http(503, "M-Pesa payments are not configured"))
    }

    async fn access_token(&self) -> AppResult<String> {
        let c = self.cfg()?;
        let response = self
            .http
            .get(format!(
                "{}/oauth/v1/generate?grant_type=client_credentials",
                c.base_url
            ))
            .basic_auth(&c.consumer_key, Some(&c.consumer_secret))
            .send()
            .await
            .map_err(|_| AppError::http(502, "M-Pesa authentication failed"))?;
        if !response.status().is_success() {
            return Err(AppError::http(502, "M-Pesa authentication failed"));
        }
        let data: Value = response
            .json()
            .await
            .map_err(|_| AppError::http(502, "M-Pesa authentication failed"))?;
        match data
            .get("access_token")
            .and_then(Value::as_str)
            .filter(|t| !t.is_empty())
        {
            Some(t) => Ok(t.to_string()),
            None => Err(AppError::http(502, "M-Pesa did not return an access token")),
        }
    }

    /// Asks Daraja for the final result of one STK Push. Succeeds only when
    /// Daraja answers for exactly this CheckoutRequestID.
    async fn query_stk(&self, checkout_request_id: &str) -> AppResult<StkQuery> {
        let c = self.cfg()?;
        let timestamp = daraja_timestamp(Utc::now());
        let token = self.access_token().await?;
        let unverified = || AppError::http(502, "Unable to verify M-Pesa transaction with Daraja");
        let response = self
            .http
            .post(format!("{}/mpesa/stkpushquery/v1/query", c.base_url))
            .bearer_auth(token)
            .json(&json!({
                "BusinessShortCode": c.shortcode,
                "Password": build_daraja_password(&c.shortcode, &c.passkey, &timestamp),
                "Timestamp": timestamp,
                "CheckoutRequestID": checkout_request_id,
            }))
            .send()
            .await
            .map_err(|_| unverified())?;
        let ok = response.status().is_success();
        let body: Value = response.json().await.map_err(|_| unverified())?;
        let matches = body.get("ResponseCode").and_then(Value::as_str) == Some("0")
            && body.get("CheckoutRequestID").and_then(Value::as_str) == Some(checkout_request_id);
        if !ok || !matches {
            let msg = ["errorMessage", "ResultDesc"]
                .iter()
                .filter_map(|k| body.get(*k).and_then(Value::as_str))
                .find(|s| !s.is_empty())
                .unwrap_or("Unable to verify M-Pesa transaction with Daraja");
            return Err(AppError::http(502, msg));
        }
        Ok(StkQuery {
            result_code: code_string(body.get("ResultCode")),
            result_desc: body.get("ResultDesc").and_then(Value::as_str).map(str::to_string),
        })
    }

    async fn set_status(&self, id: Uuid, status: &str, description: &str) -> Result<(), sqlx::Error> {
        sqlx::query(&format!(
            r#"UPDATE mpesa_payments SET status = $2::"MpesaPaymentStatus", "resultDescription" = $3, "updatedAt" = {NOW} WHERE id = $1"#
        ))
        .bind(id)
        .bind(status)
        .bind(truncate(description, 500))
        .execute(&self.pool)
        .await
        .map(|_| ())
    }

    pub async fn initiate(&self, user_id: Uuid, phone_number: &str, amount: i64) -> AppResult<Value> {
        if !(1..=250_000).contains(&amount) {
            return Err(AppError::bad_request(
                "M-Pesa amount must be a whole KES amount between 1 and 250000",
            ));
        }
        let wallet_id: Option<Uuid> =
            sqlx::query_scalar(r#"SELECT id FROM wallets WHERE "userId" = $1 AND "deletedAt" IS NULL LIMIT 1"#)
                .bind(user_id)
                .fetch_optional(&self.pool)
                .await?;
        let wallet_id = wallet_id.ok_or_else(|| AppError::not_found("wallet not found"))?;
        let phone = normalize_kenyan_phone(phone_number)
            .ok_or_else(|| AppError::bad_request("use a valid Kenyan mobile number"))?;
        let c = self.cfg()?;
        let timestamp = daraja_timestamp(Utc::now());
        let password = build_daraja_password(&c.shortcode, &c.passkey, &timestamp);
        let reference = random_hex_upper(16);
        let payment_id = Uuid::new_v4();

        sqlx::query(&format!(
            r#"INSERT INTO mpesa_payments (id, "createdAt", "updatedAt", "walletId", reference, "phoneNumber", amount, status)
               VALUES ($1, {NOW}, {NOW}, $2, $3, $4, $5, 'PENDING')"#
        ))
        .bind(payment_id)
        .bind(wallet_id)
        .bind(&reference)
        .bind(&phone)
        .bind(Decimal::from(amount))
        .execute(&self.pool)
        .await?;

        // Authentication happens before any STK request is submitted. If it
        // fails no customer prompt was sent, so the payment is safely FAILED.
        let token = match self.access_token().await {
            Ok(t) => t,
            Err(e) => {
                self.set_status(
                    payment_id,
                    "FAILED",
                    "Daraja authentication failed before STK submission",
                )
                .await?;
                return Err(e);
            }
        };

        let callback_url = format!(
            "{}{}token={}",
            c.callback_url,
            if c.callback_url.contains('?') { "&" } else { "?" },
            urlencoding::encode(&c.callback_token)
        );
        let sent = self
            .http
            .post(format!("{}/mpesa/stkpush/v1/processrequest", c.base_url))
            .bearer_auth(token)
            .json(&json!({
                "BusinessShortCode": c.shortcode, "Password": password, "Timestamp": timestamp,
                "TransactionType": "CustomerPayBillOnline", "Amount": amount, "PartyA": phone,
                "PartyB": c.shortcode, "PhoneNumber": phone, "CallBackURL": callback_url,
                "AccountReference": truncate(&reference, 12), "TransactionDesc": "Wallet deposit",
            }))
            .send()
            .await;

        // A transport or parse failure is ambiguous: Safaricom may have accepted
        // the request even though no usable response arrived.
        let ambiguous = |this: &Self| {
            let this = this.clone();
            async move {
                let _ = this
                    .set_status(
                        payment_id,
                        "REVIEW",
                        "STK initiation outcome is unknown; check Daraja before retrying",
                    )
                    .await;
                AppError::http(
                    502,
                    "Unable to confirm whether Safaricom accepted the STK request; payment is under review",
                )
            }
        };
        let response = match sent {
            Ok(r) => r,
            Err(_) => return Err(ambiguous(self).await),
        };
        let ok = response.status().is_success();
        let result: Value = match response.json().await {
            Ok(v) => v,
            Err(_) => return Err(ambiguous(self).await),
        };

        let checkout_id = result
            .get("CheckoutRequestID")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty());
        let accepted = ok && result.get("ResponseCode").and_then(Value::as_str) == Some("0");
        let checkout_id = match (accepted, checkout_id) {
            (true, Some(id)) => id.to_string(),
            _ => {
                let msg = ["errorMessage", "ResponseDescription"]
                    .iter()
                    .filter_map(|k| result.get(*k).and_then(Value::as_str))
                    .find(|s| !s.is_empty())
                    .unwrap_or("STK Push was rejected")
                    .to_string();
                self.set_status(payment_id, "FAILED", &msg).await?;
                return Err(AppError::http(502, msg));
            }
        };

        let saved = sqlx::query(&format!(
            r#"UPDATE mpesa_payments SET "merchantRequestId" = $2, "checkoutRequestId" = $3, "updatedAt" = {NOW} WHERE id = $1"#
        ))
        .bind(payment_id)
        .bind(result.get("MerchantRequestID").and_then(Value::as_str).map(|s| truncate(s, 100)))
        .bind(&checkout_id)
        .execute(&self.pool)
        .await;
        if saved.is_err() {
            let _ = self
                .set_status(
                    payment_id,
                    "REVIEW",
                    "Safaricom accepted STK request but request identifiers could not be saved; manual reconciliation required",
                )
                .await;
            return Err(AppError::http(
                503,
                "Safaricom accepted the request but its identifiers could not be saved; payment requires review",
            ));
        }

        let message = result
            .get("ResponseDescription")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .unwrap_or("STK prompt sent. Complete payment on your phone.");
        Ok(json!({ "reference": reference, "checkoutRequestId": checkout_id, "message": message, "status": "PENDING" }))
    }

    /// Handles Safaricom's result callback. Never trusts the callback alone: the
    /// CheckoutRequestID is re-verified with Daraja before any money moves.
    pub async fn callback(&self, token: Option<&str>, body: &Value) -> AppResult<Value> {
        let expected = &self.cfg()?.callback_token;
        let supplied = token.unwrap_or("");
        let same_len = supplied.len() == expected.len();
        if !(same_len && bool::from(supplied.as_bytes().ct_eq(expected.as_bytes()))) {
            return Err(AppError::unauthorized("unauthorized callback"));
        }

        let stk = body.pointer("/Body/stkCallback");
        let checkout_id = stk
            .and_then(|s| s.get("CheckoutRequestID"))
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty());
        let result_is_number = stk
            .and_then(|s| s.get("ResultCode"))
            .map(Value::is_number)
            .unwrap_or(false);
        let (Some(stk), Some(checkout_id), true) = (stk, checkout_id, result_is_number) else {
            return Err(AppError::bad_request("invalid M-Pesa callback"));
        };

        let payment: Option<PaymentRow> = sqlx::query_as(
            r#"SELECT id, "walletId", reference, amount, status::text AS status FROM mpesa_payments WHERE "checkoutRequestId" = $1"#,
        )
        .bind(checkout_id)
        .fetch_optional(&self.pool)
        .await?;
        let payment = match payment {
            Some(p) if p.status == "PENDING" || p.status == "REVIEW" => p,
            _ => return Ok(ack("Callback already processed or payment not found")),
        };

        let verification = match self.query_stk(checkout_id).await {
            Ok(v) => v,
            // Leave it pending so a retry or reconciliation can verify it later.
            Err(_) => return Ok(ack("Verification temporarily unavailable; callback may be retried")),
        };
        let Some(code) = verification.result_code else {
            return Ok(ack("Daraja has not returned a final payment result"));
        };
        if code != "0" {
            let desc = verification
                .result_desc
                .unwrap_or_else(|| "Daraja reports payment was not completed".into());
            sqlx::query(&format!(
                r#"UPDATE mpesa_payments SET status = 'FAILED', "resultDescription" = $2, "updatedAt" = {NOW}
                   WHERE id = $1 AND status IN ('PENDING', 'REVIEW')"#
            ))
            .bind(payment.id)
            .bind(truncate(&desc, 500))
            .execute(&self.pool)
            .await?;
            return Ok(ack("Accepted"));
        }

        let items = stk
            .pointer("/CallbackMetadata/Item")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let value = |name: &str| {
            items
                .iter()
                .find(|i| i.get("Name").and_then(Value::as_str) == Some(name))
                .and_then(|i| i.get("Value"))
        };
        let paid = value("Amount").and_then(value_to_decimal);
        let receipt = match value("MpesaReceiptNumber") {
            Some(Value::String(s)) if !s.is_empty() => Some(s.clone()),
            Some(Value::Number(n)) => Some(n.to_string()),
            _ => None,
        }
        .filter(|r| r.chars().count() <= 30);
        let (Some(receipt), Some(paid)) = (receipt, paid) else {
            return self.hold_for_review(payment.id).await;
        };
        if paid != payment.amount {
            return self.hold_for_review(payment.id).await;
        }

        let description = truncate(stk.get("ResultDesc").and_then(Value::as_str).unwrap_or("Success"), 500);
        match self.credit_wallet(&payment, &receipt, &description).await {
            Ok(()) => Ok(ack("Accepted")),
            Err(e) if has_sqlstate(&e, UNIQUE_VIOLATION) => {
                // Another delivery of the same callback may have won the race.
                let status: Option<String> =
                    sqlx::query_scalar("SELECT status::text FROM mpesa_payments WHERE id = $1")
                        .bind(payment.id)
                        .fetch_optional(&self.pool)
                        .await?;
                if status.as_deref() == Some("SUCCESSFUL") {
                    Ok(ack("Accepted"))
                } else {
                    Err(e.into())
                }
            }
            Err(e) => Err(e.into()),
        }
    }

    async fn hold_for_review(&self, id: Uuid) -> AppResult<Value> {
        sqlx::query(&format!(
            r#"UPDATE mpesa_payments SET status = 'REVIEW', "updatedAt" = {NOW},
               "resultDescription" = 'Daraja confirmed success but callback amount or receipt was missing or mismatched'
               WHERE id = $1 AND status IN ('PENDING', 'REVIEW')"#
        ))
        .bind(id)
        .execute(&self.pool)
        .await?;
        Ok(ack("Accepted for review"))
    }

    /// Writes the ledger credit and marks the payment successful atomically.
    /// The payment row lock makes concurrent duplicate callbacks credit once.
    async fn credit_wallet(&self, payment: &PaymentRow, receipt: &str, description: &str) -> Result<(), sqlx::Error> {
        let mut tx = self.pool.begin().await?;
        let current: Option<String> =
            sqlx::query_scalar("SELECT status::text FROM mpesa_payments WHERE id = $1 FOR UPDATE")
                .bind(payment.id)
                .fetch_optional(&mut *tx)
                .await?;
        if !matches!(current.as_deref(), Some("PENDING") | Some("REVIEW")) {
            return tx.rollback().await;
        }
        sqlx::query(&format!(
            r#"INSERT INTO transactions (id, "createdAt", "updatedAt", "walletId", amount, reference, "type", status)
               VALUES ($1, {NOW}, {NOW}, $2, $3, $4, 'CREDIT', 'SUCCESSFUL')"#
        ))
        .bind(Uuid::new_v4())
        .bind(payment.wallet_id)
        .bind(payment.amount)
        .bind(&payment.reference)
        .execute(&mut *tx)
        .await?;
        sqlx::query(&format!(
            r#"UPDATE mpesa_payments SET status = 'SUCCESSFUL', "mpesaReceiptNumber" = $2, "resultDescription" = $3, "updatedAt" = {NOW}
               WHERE id = $1"#
        ))
        .bind(payment.id)
        .bind(receipt)
        .bind(description)
        .execute(&mut *tx)
        .await?;
        tx.commit().await
    }

    /// For a scheduled job. A query-only success cannot safely credit a wallet
    /// (the query has no receipt metadata), so it moves to REVIEW until a valid
    /// callback supplies and validates that metadata.
    pub async fn reconcile_pending_payments(&self, limit: i64) -> AppResult<ReconcileSummary> {
        let pending: Vec<(Uuid, String)> = sqlx::query_as(
            r#"SELECT id, "checkoutRequestId" FROM mpesa_payments
               WHERE status = 'PENDING' AND "checkoutRequestId" IS NOT NULL
               ORDER BY "createdAt" ASC LIMIT $1"#,
        )
        .bind(limit.clamp(1, 500))
        .fetch_all(&self.pool)
        .await?;

        let mut summary = ReconcileSummary::default();
        for (id, checkout_id) in pending {
            summary.checked += 1;
            let result = match self.query_stk(&checkout_id).await {
                Ok(r) => r,
                Err(_) => {
                    summary.errors += 1;
                    continue;
                }
            };
            let Some(code) = result.result_code else {
                summary.still_pending += 1;
                continue;
            };
            let (status, desc) = if code != "0" {
                (
                    "FAILED",
                    result
                        .result_desc
                        .unwrap_or_else(|| "Daraja reports payment was not completed".into()),
                )
            } else {
                (
                    "REVIEW",
                    "Daraja confirms payment success; awaiting callback receipt metadata".to_string(),
                )
            };
            let updated = sqlx::query(&format!(
                r#"UPDATE mpesa_payments SET status = $2::"MpesaPaymentStatus", "resultDescription" = $3, "updatedAt" = {NOW}
                   WHERE id = $1 AND status = 'PENDING'"#
            ))
            .bind(id)
            .bind(status)
            .bind(truncate(&desc, 500))
            .execute(&self.pool)
            .await;
            match updated {
                Ok(r) if r.rows_affected() > 0 => {
                    if status == "FAILED" {
                        summary.failed += 1
                    } else {
                        summary.needs_review += 1
                    }
                }
                Ok(_) => {}
                Err(_) => summary.errors += 1,
            }
        }
        Ok(summary)
    }

    pub async fn status(&self, user_id: Uuid, reference: &str) -> AppResult<Value> {
        let row: Option<StatusRow> = sqlx::query_as(
            r#"SELECT p.reference, p.amount, p."phoneNumber", p.status::text AS status, p."mpesaReceiptNumber",
                      p."resultDescription", p."createdAt"
               FROM mpesa_payments p JOIN wallets w ON w.id = p."walletId"
               WHERE p.reference = $1 AND w."userId" = $2 LIMIT 1"#,
        )
        .bind(reference)
        .bind(user_id)
        .fetch_optional(&self.pool)
        .await?;
        let row = row.ok_or_else(|| AppError::not_found("payment not found"))?;
        let body = StatusBody {
            reference: row.reference,
            amount: json_number(row.amount),
            phone_number: row.phone_number,
            status: row.status,
            receipt: row.receipt,
            description: row.description,
            created_at: row.created_at,
            currency: "KES",
        };
        serde_json::to_value(body).map_err(|e| AppError::Internal(e.to_string()))
    }
}
