mod common;

use axum::http::{Method, StatusCode};
use common::*;
use serde_json::json;
use sqlx::PgPool;

#[sqlx::test(migrator = "wallet_system_api::MIGRATOR")]
async fn full_wallet_flow(pool: PgPool) {
    let app = app(pool, config(None, true));
    let alice = register(&app, "Alice@Example.com").await;
    let bob = register(&app, "bob@example.com").await;

    // Duplicate registration (case-insensitive), bad login, good login.
    let (s, b) = call(
        &app,
        Method::POST,
        "/api/auth/register",
        None,
        Some(json!({ "email": "alice@example.com", "password": "Passw0rd!" })),
    )
    .await;
    assert_eq!(
        (s, b["message"].as_str()),
        (StatusCode::NOT_ACCEPTABLE, Some("user already exists"))
    );
    let (s, _) = call(
        &app,
        Method::POST,
        "/api/auth/login",
        None,
        Some(json!({ "email": "alice@example.com", "password": "nope" })),
    )
    .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    let (s, b) = call(
        &app,
        Method::POST,
        "/api/auth/login",
        None,
        Some(json!({ "email": "ALICE@example.com", "password": "Passw0rd!" })),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let refresh = b["tokens"]["refresh"].as_str().unwrap().to_string();
    let (s, b) = call(
        &app,
        Method::POST,
        "/api/auth/refresh-token",
        None,
        Some(json!({ "token": refresh })),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{b}");
    let (s, _) = call(
        &app,
        Method::POST,
        "/api/auth/refresh-token",
        None,
        Some(json!({ "token": alice })),
    )
    .await;
    assert_eq!(
        s,
        StatusCode::UNAUTHORIZED,
        "an access token must not work as a refresh token"
    );

    // Wallet lifecycle (trailing slashes are accepted).
    let (s, _) = call(&app, Method::GET, "/api/wallet/", None, None).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    let _alice_addr = create_wallet(&app, &alice, "alice-pass-1").await;
    let bob_addr = create_wallet(&app, &bob, "bob-pass-12").await;
    let (s, _) = call(
        &app,
        Method::POST,
        "/api/wallet/",
        Some(&alice),
        Some(json!({ "passphrase": "another-pass" })),
    )
    .await;
    assert_eq!(s, StatusCode::CONFLICT);
    let (s, w) = call(&app, Method::GET, "/api/wallet/", Some(&alice), None).await;
    assert_eq!(
        (s, &w["balance"], w["currency"].as_str()),
        (StatusCode::OK, &json!(0), Some("KES"))
    );

    // Deposit, withdraw, transfer.
    let (s, b) = call(
        &app,
        Method::POST,
        "/api/wallet/deposit",
        Some(&alice),
        Some(json!({ "amount": 100.5 })),
    )
    .await;
    assert_eq!((s, &b["balance"]), (StatusCode::CREATED, &json!(100.5)), "{b}");
    let (s, _) = call(
        &app,
        Method::POST,
        "/api/wallet/deposit",
        Some(&alice),
        Some(json!({ "amount": 1.234 })),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, _) = call(
        &app,
        Method::POST,
        "/api/wallet/withdraw",
        Some(&alice),
        Some(json!({ "amount": 10, "passphrase": "wrong-pass" })),
    )
    .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, b) = call(
        &app,
        Method::POST,
        "/api/wallet/withdraw",
        Some(&alice),
        Some(json!({ "amount": 500, "passphrase": "alice-pass-1" })),
    )
    .await;
    assert_eq!(
        (s, b["message"].as_str()),
        (StatusCode::CONFLICT, Some("insufficient balance"))
    );
    let (s, b) = call(
        &app,
        Method::POST,
        "/api/wallet/withdraw",
        Some(&alice),
        Some(json!({ "amount": 0.5, "passphrase": "alice-pass-1" })),
    )
    .await;
    assert_eq!((s, &b["balance"]), (StatusCode::CREATED, &json!(100)));

    let (s, b) = call(
        &app,
        Method::POST,
        "/api/wallet/transfer",
        Some(&alice),
        Some(json!({ "recipientAddress": bob_addr, "amount": 40.25, "passphrase": "alice-pass-1" })),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED, "{b}");
    assert_eq!((&b["senderBalance"], b["status"].as_str()), (&json!(59.75), Some("SUCCESSFUL")));
    assert!(b.get("recipientBalance").is_none(), "recipient balance must not be exposed to the sender");
    let (s, b) = call(
        &app,
        Method::POST,
        "/api/wallet/transfer",
        Some(&alice),
        Some(json!({ "recipientAddress": "NOPE", "amount": 1, "passphrase": "alice-pass-1" })),
    )
    .await;
    assert_eq!(
        (s, b["message"].as_str()),
        (StatusCode::NOT_FOUND, Some("recipient wallet not found"))
    );

    let (_, w) = call(&app, Method::GET, "/api/wallet", Some(&bob), None).await;
    assert_eq!(w["balance"], json!(40.25));

    // Transaction history: Prisma-style string amounts, newest first, paginated.
    let (s, t) = call(
        &app,
        Method::GET,
        "/api/wallet/transactions?page=1&limit=2",
        Some(&alice),
        None,
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(
        t["pagination"],
        json!({ "page": 1, "limit": 2, "total": 3, "pages": 2 })
    );
    assert_eq!(t["items"][0]["amount"], json!("40.25"));
    assert_eq!(t["items"][0]["type"], json!("DEBIT"));
    assert!(t["items"][0]["createdAt"].as_str().unwrap().ends_with('Z'));

    // Passphrase change, then closing: only allowed at zero balance.
    let (s, _) = call(
        &app,
        Method::PATCH,
        "/api/wallet",
        Some(&alice),
        Some(json!({ "passphrase": "new-alice-pass" })),
    )
    .await;
    assert_eq!(s, StatusCode::ACCEPTED);
    let (s, _) = call(&app, Method::DELETE, "/api/wallet", Some(&alice), None).await;
    assert_eq!(s, StatusCode::CONFLICT);
    let (s, _) = call(
        &app,
        Method::POST,
        "/api/wallet/withdraw",
        Some(&alice),
        Some(json!({ "amount": 59.75, "passphrase": "new-alice-pass" })),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED);
    let (s, _) = call(&app, Method::DELETE, "/api/wallet", Some(&alice), None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (s, _) = call(&app, Method::GET, "/api/wallet", Some(&alice), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrator = "wallet_system_api::MIGRATOR")]
async fn manual_deposits_are_off_by_default_and_validation_shape_matches(pool: PgPool) {
    let app = app(pool, config(None, false));
    let token = register(&app, "carol@example.com").await;
    create_wallet(&app, &token, "carol-pass-1").await;
    let (s, _) = call(
        &app,
        Method::POST,
        "/api/wallet/deposit",
        Some(&token),
        Some(json!({ "amount": 10 })),
    )
    .await;
    assert_eq!(s, StatusCode::FORBIDDEN);

    let (s, b) = call(
        &app,
        Method::POST,
        "/api/auth/register",
        None,
        Some(json!({ "email": "x", "password": "weak", "admin": true })),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let fields: Vec<&str> = b["errors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["field"].as_str().unwrap())
        .collect();
    assert!(
        fields.contains(&"email") && fields.contains(&"password") && fields.contains(&"admin"),
        "{b}"
    );

    let (s, b) = call(&app, Method::GET, "/api/nothing-here", None, None).await;
    assert_eq!((s, b["message"].as_str()), (StatusCode::NOT_FOUND, Some("not found")));
    let (s, b) = call(&app, Method::GET, "/health", None, None).await;
    assert_eq!((s, b["status"].as_str()), (StatusCode::OK, Some("ok")));
    let (s, b) = call(&app, Method::GET, "/ready", None, None).await;
    assert_eq!((s, b["database"].as_str()), (StatusCode::OK, Some("connected")));
}

#[sqlx::test(migrator = "wallet_system_api::MIGRATOR")]
async fn concurrent_withdrawals_never_overdraw(pool: PgPool) {
    let app = app(pool.clone(), config(None, true));
    let token = register(&app, "dave@example.com").await;
    create_wallet(&app, &token, "dave-pass-12").await;
    call(
        &app,
        Method::POST,
        "/api/wallet/deposit",
        Some(&token),
        Some(json!({ "amount": 100 })),
    )
    .await;

    let mut tasks = Vec::new();
    for _ in 0..8 {
        let (app, token) = (app.clone(), token.clone());
        tasks.push(tokio::spawn(async move {
            call(
                &app,
                Method::POST,
                "/api/wallet/withdraw",
                Some(&token),
                Some(json!({ "amount": 30, "passphrase": "dave-pass-12" })),
            )
            .await
            .0
        }));
    }
    let mut ok = 0;
    for t in tasks {
        match t.await.unwrap() {
            StatusCode::CREATED => ok += 1,
            StatusCode::CONFLICT => {}
            other => panic!("unexpected status {other}"),
        }
    }
    assert_eq!(ok, 3, "only three 30-unit withdrawals fit into 100");
    let (_, w) = call(&app, Method::GET, "/api/wallet", Some(&token), None).await;
    assert_eq!(w["balance"], json!(10));
}

#[sqlx::test(migrator = "wallet_system_api::MIGRATOR")]
async fn opposite_concurrent_transfers_do_not_deadlock(pool: PgPool) {
    let app = app(pool, config(None, true));
    let (a, b) = (
        register(&app, "a@example.com").await,
        register(&app, "b@example.com").await,
    );
    let addr_a = create_wallet(&app, &a, "pass-for-a-1").await;
    let addr_b = create_wallet(&app, &b, "pass-for-b-1").await;
    for t in [&a, &b] {
        call(
            &app,
            Method::POST,
            "/api/wallet/deposit",
            Some(t),
            Some(json!({ "amount": 100 })),
        )
        .await;
    }
    let mut tasks = Vec::new();
    for i in 0..6 {
        let app = app.clone();
        let (token, to, pass) = if i % 2 == 0 {
            (a.clone(), addr_b.clone(), "pass-for-a-1")
        } else {
            (b.clone(), addr_a.clone(), "pass-for-b-1")
        };
        tasks.push(tokio::spawn(async move {
            call(
                &app,
                Method::POST,
                "/api/wallet/transfer",
                Some(&token),
                Some(json!({ "recipientAddress": to, "amount": 5, "passphrase": pass })),
            )
            .await
            .0
        }));
    }
    for t in tasks {
        assert_eq!(t.await.unwrap(), StatusCode::CREATED);
    }
    let (_, wa) = call(&app, Method::GET, "/api/wallet", Some(&a), None).await;
    let (_, wb) = call(&app, Method::GET, "/api/wallet", Some(&b), None).await;
    assert_eq!(wa["balance"].as_i64().unwrap() + wb["balance"].as_i64().unwrap(), 200);
}

#[sqlx::test(migrator = "wallet_system_api::MIGRATOR")]
async fn auth_endpoints_are_rate_limited_but_other_routes_are_not(pool: PgPool) {
    let app = app(pool, config(None, false));
    let mut last = StatusCode::OK;
    for _ in 0..11 {
        last = call(
            &app,
            Method::POST,
            "/api/auth/login",
            None,
            Some(json!({ "email": "nobody@example.com", "password": "x" })),
        )
        .await
        .0;
    }
    assert_eq!(last, StatusCode::TOO_MANY_REQUESTS);
    let (s, _) = call(&app, Method::GET, "/health", None, None).await;
    assert_eq!(s, StatusCode::OK);
}

#[sqlx::test(migrator = "wallet_system_api::MIGRATOR")]
async fn wallet_addresses_are_unique(pool: PgPool) {
    let app = app(pool.clone(), config(None, false));
    let (a, b) = (
        register(&app, "u1@example.com").await,
        register(&app, "u2@example.com").await,
    );
    let addr = create_wallet(&app, &a, "pass-for-u1-1").await;
    create_wallet(&app, &b, "pass-for-u2-1").await;
    let dup = sqlx::query(r#"UPDATE wallets SET address = $1 WHERE address <> $1"#)
        .bind(&addr)
        .execute(&pool)
        .await;
    assert!(dup.is_err(), "the database must reject duplicate addresses");
}
