# Wallet System API (Rust)

A Rust rewrite of the TypeScript/Express/Prisma wallet API: authentication, wallet lifecycle, a ledger-based balance, withdrawals, transfers, transaction history and Safaricom M-Pesa STK Push deposits. Same routes, same JSON shapes, same PostgreSQL schema.

> **Financial safety:** this is an integration foundation, not a licensed payment institution. Start in Daraja sandbox. Before handling real customer funds, complete Safaricom onboarding, secure callback delivery, independent reconciliation, monitoring and legal/compliance reviews. Never enable client-originated manual deposits in production.

## Stack

- Rust, [axum](https://github.com/tokio-rs/axum) 0.7, tokio
- PostgreSQL via [sqlx](https://github.com/launchbadge/sqlx) (runtime-checked queries, embedded migrations)
- `rust_decimal` for money (`NUMERIC(18,2)`), never floats
- Argon2id (same parameters as the old `argon2` package; existing hashes keep working) and HS256 JWTs
- Daraja STK Push via `reqwest` + rustls

## Run locally

```sh
cp .env.sample .env      # set strong, different JWT secrets
docker compose up -d     # PostgreSQL
cargo run                # applies migrations, listens on $PORT (default 3000)
cargo test               # needs DATABASE_URL pointing at a Postgres server
```

`#[sqlx::test]` creates and drops a throwaway database per test, so the `DATABASE_URL` user needs `CREATEDB`.

Health: `GET /health` (liveness), `GET /ready` (checks PostgreSQL, `503` if unavailable).

## Using an existing database

The schema is unchanged. `migrations/0001_initial_schema.sql` is idempotent (`IF NOT EXISTS` everywhere), so it is a no-op on a database that Prisma already migrated; `?schema=public` in `DATABASE_URL` is understood. Set `RUN_MIGRATIONS=false` if you prefer to manage the schema yourself. Prisma's `_prisma_migrations` table can stay or be dropped.

## Routes

All routes except auth and the Daraja callback need `Authorization: Bearer <access-token>`. Trailing slashes are optional.

| Method | Endpoint | Purpose |
| --- | --- | --- |
| POST | `/api/auth/register` | Register |
| POST | `/api/auth/login` | Login |
| POST | `/api/auth/refresh-token` | Refresh tokens |
| POST / GET / PATCH / DELETE | `/api/wallet` | Create / read / change passphrase / close (zero balance only) |
| POST | `/api/wallet/deposit` | Manual deposit (`ALLOW_MANUAL_DEPOSITS=true`, dev only) |
| POST | `/api/wallet/withdraw` | Withdraw |
| POST | `/api/wallet/transfer` | Transfer to another wallet address |
| GET | `/api/wallet/transactions?page=1&limit=20` | Transaction history |
| POST | `/api/mpesa/stk-push` | Initiate M-Pesa deposit |
| GET | `/api/mpesa/payments/{reference}` | Payment status |
| POST | `/api/mpesa/callback?token=…` | Daraja result callback (public, token-protected) |

## M-Pesa

Configure `MPESA_*` variables as in `.env.sample` (sandbox first). A callback never credits a wallet on its own word: the service re-queries Daraja's STK Push Query for the same `CheckoutRequestID`, checks amount and receipt, and credits the ledger in the same transaction that marks the payment `SUCCESSFUL` (row-locked, so duplicate or concurrent callbacks credit once). Inconsistent metadata goes to `REVIEW`; Daraja outages leave the payment `PENDING` for a retry.

Schedule the reconciliation job (e.g. every 5 minutes) and alert on non-zero exit codes or payments stuck in `REVIEW`:

```sh
reconcile-mpesa      # or: cargo run --bin reconcile-mpesa
```

Query-confirmed successes without callback metadata move to `REVIEW` and are never credited automatically. STK timestamps use Africa/Nairobi time (fixed UTC+3).

## Behaviour that differs from the TypeScript service

These are deliberate fixes found while porting (items 1 and 2 come from reading the Express router order; the original was not executed). Everything else is intended to be wire-compatible.

1. **The M-Pesa callback is reachable.** In the Express app, `walletRouter.use(jwtMiddleware)` ran for every `/api/*` request that reached it, including `POST /api/mpesa/callback`, so Safaricom's un-authenticated callback would get `401`. Auth is now scoped to the protected routes only (covered by a test).
2. **Rate limits are scoped as documented.** `authRouter.use(authRateLimiter)` applied the 10-per-15-minutes auth limit to *every* API request. It now applies only to `/api/auth/*`. `/health` and `/ready` are not rate limited.
3. **`recipientBalance` is no longer returned from `POST /api/wallet/transfer`.** The old value was overstated by `amount` (the credit was counted twice) and it exposed the recipient's balance to the sender. This is an API change: clients must stop reading the field.
4. **Row locks instead of serializable retries.** Withdrawals and transfers lock the wallet row(s) (in id order) so concurrent requests queue instead of failing with serialization errors. Serialization/deadlock errors still map to `409`.
5. **Exact money arithmetic**, with amounts limited to 2 decimals and `<= 1e12`; unparseable or oversized input is `400` rather than a database error.
6. **Internal errors no longer leak.** Unexpected failures return `500 {"message":"internal server error"}` and are logged; previously `error.message` was echoed to clients. Invalid refresh tokens return `401` (previously `500`).
7. Startup fails fast if a JWT secret/expiry/issuer is missing or the access and refresh secrets are identical.
8. Daraja HTTP calls have a 30 s timeout; the access log omits query strings (the callback URL carries a secret) and writes to stdout instead of `access.log`.
9. Only `application/json` bodies are supported (the old `urlencoded` parser is gone), and `email` is limited to 100 characters to match the column.

10. `wallets.address` now has a unique index (migration `0002`; skipped with a warning if an existing database already contains duplicates) and wallet creation retries on the rare address collision.

## Deployment

Build the Docker image (multi-stage, non-root, ~one small binary), run it behind HTTPS with a managed PostgreSQL, use `/health` and `/ready` for probes, and set `TRUST_PROXY=true` only when behind a proxy you control. The in-memory rate limiter is per-process: with more than one replica, enforce limits at the edge too.

## Remaining production requirements

- Safaricom production credentials, callback verification and monitoring of `REVIEW` payments
- Refresh-token rotation/revocation and persistent sessions
- Audit logs, fraud controls, limits and KYC/AML compliance
