mod common;

use axum::http::{Method, StatusCode};
use common::*;
use serde_json::{json, Value};
use sqlx::PgPool;

struct Ctx {
    app: App,
    token: String,
    mock: SharedMock,
    base: String,
    pool: PgPool,
}

async fn setup(pool: PgPool) -> Ctx {
    let (base, mock) = start_mock().await;
    let app = app(pool.clone(), config(Some(&base), false));
    let token = register(&app, "mpesa@example.com").await;
    create_wallet(&app, &token, "mpesa-pass-1").await;
    Ctx {
        app,
        token,
        mock,
        base,
        pool,
    }
}

async fn stk(c: &Ctx, amount: i64) -> (StatusCode, Value) {
    call(
        &c.app,
        Method::POST,
        "/api/mpesa/stk-push/",
        Some(&c.token),
        Some(json!({ "phoneNumber": "0712345678", "amount": amount })),
    )
    .await
}

async fn post_callback(c: &Ctx, token: &str, body: Value) -> (StatusCode, Value) {
    call(
        &c.app,
        Method::POST,
        &format!("/api/mpesa/callback/?token={token}"),
        None,
        Some(body),
    )
    .await
}

async fn payment_status(c: &Ctx, reference: &str) -> String {
    let (s, b) = call(
        &c.app,
        Method::GET,
        &format!("/api/mpesa/payments/{reference}/"),
        Some(&c.token),
        None,
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{b}");
    b["status"].as_str().unwrap().to_string()
}

async fn balance(c: &Ctx) -> Value {
    call(&c.app, Method::GET, "/api/wallet", Some(&c.token), None).await.1["balance"].clone()
}

#[sqlx::test(migrator = "wallet_system_api::MIGRATOR")]
async fn verified_callback_credits_the_wallet_exactly_once(pool: PgPool) {
    let c = setup(pool).await;
    let (s, b) = stk(&c, 250).await;
    assert_eq!(s, StatusCode::ACCEPTED, "{b}");
    let reference = b["reference"].as_str().unwrap().to_string();
    assert_eq!(
        (b["checkoutRequestId"].as_str(), b["status"].as_str()),
        (Some("ws_CO_1"), Some("PENDING"))
    );
    assert_eq!(reference.len(), 32);

    // Regression: the callback must be reachable without a bearer token.
    let (s, b) = post_callback(&c, CALLBACK_TOKEN, callback_body("ws_CO_1", json!(250), "RCP123")).await;
    assert_eq!((s, b["ResultCode"].as_i64()), (StatusCode::OK, Some(0)), "{b}");
    assert_eq!(payment_status(&c, &reference).await, "SUCCESSFUL");
    assert_eq!(balance(&c).await, json!(250));

    // Safaricom retries: no double credit, and no further Daraja calls.
    let calls = c.mock.lock().unwrap().query_calls;
    let (s, b) = post_callback(&c, CALLBACK_TOKEN, callback_body("ws_CO_1", json!(250), "RCP123")).await;
    assert_eq!(
        (s, b["ResultDesc"].as_str()),
        (StatusCode::OK, Some("Callback already processed or payment not found"))
    );
    assert_eq!(c.mock.lock().unwrap().query_calls, calls);
    assert_eq!(balance(&c).await, json!(250));

    let (_, p) = call(
        &c.app,
        Method::GET,
        &format!("/api/mpesa/payments/{reference}"),
        Some(&c.token),
        None,
    )
    .await;
    assert_eq!(
        (p["mpesaReceiptNumber"].as_str(), &p["amount"], p["currency"].as_str()),
        (Some("RCP123"), &json!(250), Some("KES"))
    );
}

#[sqlx::test(migrator = "wallet_system_api::MIGRATOR")]
async fn concurrent_duplicate_callbacks_credit_once(pool: PgPool) {
    let c = setup(pool).await;
    stk(&c, 100).await;
    let mut tasks = Vec::new();
    for _ in 0..5 {
        let app = c.app.clone();
        tasks.push(tokio::spawn(async move {
            call(
                &app,
                Method::POST,
                &format!("/api/mpesa/callback?token={CALLBACK_TOKEN}"),
                None,
                Some(callback_body("ws_CO_1", json!(100), "RCPDUP")),
            )
            .await
            .0
        }));
    }
    for t in tasks {
        assert_eq!(t.await.unwrap(), StatusCode::OK);
    }
    assert_eq!(balance(&c).await, json!(100));
}

#[sqlx::test(migrator = "wallet_system_api::MIGRATOR")]
async fn callback_rejects_bad_tokens_and_bad_bodies(pool: PgPool) {
    let c = setup(pool).await;
    stk(&c, 100).await;
    let (s, _) = post_callback(&c, "wrong", callback_body("ws_CO_1", json!(100), "R1")).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    let (s, _) = call(
        &c.app,
        Method::POST,
        "/api/mpesa/callback",
        None,
        Some(callback_body("ws_CO_1", json!(100), "R1")),
    )
    .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    let (s, _) = post_callback(&c, CALLBACK_TOKEN, json!({ "Body": {} })).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert_eq!(
        c.mock.lock().unwrap().query_calls,
        0,
        "unauthenticated callbacks must never reach Daraja"
    );
    assert_eq!(balance(&c).await, json!(0));
}

#[sqlx::test(migrator = "wallet_system_api::MIGRATOR")]
async fn unverifiable_callback_leaves_payment_pending(pool: PgPool) {
    let c = setup(pool).await;
    let (_, b) = stk(&c, 100).await;
    let reference = b["reference"].as_str().unwrap().to_string();
    c.mock.lock().unwrap().query = "error";
    let (s, b) = post_callback(&c, CALLBACK_TOKEN, callback_body("ws_CO_1", json!(100), "R1")).await;
    assert_eq!(
        (s, b["ResultDesc"].as_str()),
        (
            StatusCode::OK,
            Some("Verification temporarily unavailable; callback may be retried")
        )
    );
    assert_eq!(payment_status(&c, &reference).await, "PENDING");
    assert_eq!(balance(&c).await, json!(0));
}

#[sqlx::test(migrator = "wallet_system_api::MIGRATOR")]
async fn cancelled_payment_is_marked_failed(pool: PgPool) {
    let c = setup(pool).await;
    let (_, b) = stk(&c, 100).await;
    let reference = b["reference"].as_str().unwrap().to_string();
    c.mock.lock().unwrap().query = "cancelled";
    post_callback(&c, CALLBACK_TOKEN, callback_body("ws_CO_1", json!(100), "R1")).await;
    assert_eq!(payment_status(&c, &reference).await, "FAILED");
    assert_eq!(balance(&c).await, json!(0));
}

#[sqlx::test(migrator = "wallet_system_api::MIGRATOR")]
async fn amount_mismatch_goes_to_review_without_crediting(pool: PgPool) {
    let c = setup(pool).await;
    let (_, b) = stk(&c, 100).await;
    let reference = b["reference"].as_str().unwrap().to_string();
    let (_, r) = post_callback(&c, CALLBACK_TOKEN, callback_body("ws_CO_1", json!(1), "R1")).await;
    assert_eq!(r["ResultDesc"], json!("Accepted for review"));
    assert_eq!(payment_status(&c, &reference).await, "REVIEW");
    assert_eq!(balance(&c).await, json!(0));
}

#[sqlx::test(migrator = "wallet_system_api::MIGRATOR")]
async fn stk_initiation_failure_modes(pool: PgPool) {
    let c = setup(pool).await;

    // Daraja authentication fails: nothing was sent to the customer -> FAILED.
    c.mock.lock().unwrap().oauth_ok = false;
    let (s, _) = stk(&c, 100).await;
    assert_eq!(s, StatusCode::BAD_GATEWAY);
    let status: String = sqlx::query_scalar("SELECT status::text FROM mpesa_payments")
        .fetch_one(&c.pool)
        .await
        .unwrap();
    assert_eq!(status, "FAILED");
    c.mock.lock().unwrap().oauth_ok = true;

    // Safaricom explicitly rejects the push -> FAILED with its message.
    sqlx::query("DELETE FROM mpesa_payments")
        .execute(&c.pool)
        .await
        .unwrap();
    c.mock.lock().unwrap().push = "reject";
    let (s, b) = stk(&c, 100).await;
    assert_eq!(
        (s, b["message"].as_str()),
        (StatusCode::BAD_GATEWAY, Some("Bad Request - Invalid PhoneNumber"))
    );
    let status: String = sqlx::query_scalar("SELECT status::text FROM mpesa_payments")
        .fetch_one(&c.pool)
        .await
        .unwrap();
    assert_eq!(status, "FAILED");

    // An unreadable response is ambiguous (the prompt may have been sent) -> REVIEW.
    sqlx::query("DELETE FROM mpesa_payments")
        .execute(&c.pool)
        .await
        .unwrap();
    c.mock.lock().unwrap().push = "garbage";
    let (s, _) = stk(&c, 100).await;
    assert_eq!(s, StatusCode::BAD_GATEWAY);
    let status: String = sqlx::query_scalar("SELECT status::text FROM mpesa_payments")
        .fetch_one(&c.pool)
        .await
        .unwrap();
    assert_eq!(status, "REVIEW");
}

#[sqlx::test(migrator = "wallet_system_api::MIGRATOR")]
async fn stk_validation_and_other_users_cannot_see_payments(pool: PgPool) {
    let c = setup(pool).await;
    let (s, _) = stk(&c, 0).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, _) = call(
        &c.app,
        Method::POST,
        "/api/mpesa/stk-push",
        Some(&c.token),
        Some(json!({ "phoneNumber": "0612345678", "amount": 10 })),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);

    let (_, b) = stk(&c, 100).await;
    let reference = b["reference"].as_str().unwrap();
    let other = register(&c.app, "other@example.com").await;
    let (s, _) = call(
        &c.app,
        Method::GET,
        &format!("/api/mpesa/payments/{reference}"),
        Some(&other),
        None,
    )
    .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrator = "wallet_system_api::MIGRATOR")]
async fn unconfigured_mpesa_answers_503(pool: PgPool) {
    let app = app(pool, config(None, false));
    let token = register(&app, "nomp@example.com").await;
    create_wallet(&app, &token, "nompesa-pass").await;
    let (s, _) = call(
        &app,
        Method::POST,
        "/api/mpesa/stk-push",
        Some(&token),
        Some(json!({ "phoneNumber": "0712345678", "amount": 10 })),
    )
    .await;
    assert_eq!(s, StatusCode::SERVICE_UNAVAILABLE);
    let (s, _) = call(&app, Method::POST, "/api/mpesa/callback?token=x", None, Some(json!({}))).await;
    assert_eq!(s, StatusCode::SERVICE_UNAVAILABLE);
}

#[sqlx::test(migrator = "wallet_system_api::MIGRATOR")]
async fn reconciliation_moves_stale_payments_out_of_pending(pool: PgPool) {
    use wallet_system_api::mpesa::MpesaService;
    let c = setup(pool.clone()).await;
    let (_, b) = stk(&c, 100).await;
    let reference = b["reference"].as_str().unwrap().to_string();
    let cfg = std::sync::Arc::new(config(Some(&c.base), false));
    let svc = MpesaService::new(pool, cfg, reqwest::Client::new());

    c.mock.lock().unwrap().query = "pending";
    let s = svc.reconcile_pending_payments(100).await.unwrap();
    assert_eq!((s.checked, s.still_pending), (1, 1));
    c.mock.lock().unwrap().query = "success";
    let s = svc.reconcile_pending_payments(100).await.unwrap();
    assert_eq!(s.needs_review, 1);
    // Query-only success must never credit the wallet by itself.
    assert_eq!(payment_status(&c, &reference).await, "REVIEW");
    assert_eq!(balance(&c).await, json!(0));
}
