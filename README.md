# Wallet System API

A TypeScript, Express, Prisma and PostgreSQL wallet API with authentication, wallet lifecycle management, a ledger-based balance, withdrawals, transfers, transaction history and Safaricom M-Pesa STK Push deposits.

> **Financial safety:** this is an integration foundation, not a licensed payment institution. Start in Daraja sandbox. Before handling real customer funds, complete Safaricom onboarding, secure callback delivery, independent transaction reconciliation, operational monitoring and legal/compliance reviews. Never enable client-originated manual deposits in production.

## Stack

- Bun + TypeScript, Express 4
- PostgreSQL + Prisma
- Decimal(18,2) ledger amounts
- Argon2 password/passphrase hashing and JWT authentication
- Safaricom Daraja STK Push (sandbox/production configurable)

## Run locally

1. Copy `.env.sample` to `.env` and configure PostgreSQL and strong JWT secrets.
2. Start PostgreSQL with `docker compose up -d`.
3. Run `bun install && bunx prisma generate && bunx prisma migrate deploy`.
4. Start with `bun run dev`.

Health checks: `GET /health` reports process liveness; `GET /ready` verifies PostgreSQL connectivity and returns `503` when the database is unavailable.

## M-Pesa setup

Create an app in the [Safaricom Daraja developer portal](https://developer.safaricom.co.ke/) and configure the credentials below in your deployment secret manager. Use sandbox credentials and the sandbox shortcode/passkey for development. Set `MPESA_ENVIRONMENT=production` only after Safaricom has approved your production app and shortcode.

| Variable | Purpose |
| --- | --- |
| `MPESA_ENVIRONMENT` | `sandbox` or `production` |
| `MPESA_CONSUMER_KEY` | Daraja consumer key |
| `MPESA_CONSUMER_SECRET` | Daraja consumer secret |
| `MPESA_SHORTCODE` | PayBill shortcode |
| `MPESA_PASSKEY` | Lipa na M-Pesa Online passkey |
| `MPESA_CALLBACK_URL` | Public HTTPS callback endpoint, without the token query parameter |
| `MPESA_CALLBACK_TOKEN` | Long random callback URL secret |

The API obtains an OAuth access token, initiates an STK Push and stores the payment as pending. Before a successful callback can credit a wallet, the service queries Daraja's STK Push Query endpoint and confirms the same CheckoutRequestID has a successful ResultCode. It then checks the callback amount and receipt and credits the wallet in the same database transaction that marks the payment successful. Duplicate callbacks are handled idempotently; incomplete or inconsistent metadata is held in review. Daraja query failures leave the payment pending so it can be retried or reconciled. A scheduled reconciliation command (`bun run reconcile:mpesa`) checks pending requests that have a CheckoutRequestID. Confirmed failures are marked failed; query-confirmed successes without callback receipt metadata are moved to `REVIEW` and are never credited automatically. A later valid callback can still complete a `REVIEW` payment after its amount and receipt are checked. Schedule this command with your hosting provider's cron-job feature (for example, every 5 minutes), and alert on non-zero exit codes or payments remaining in `REVIEW`. The callback token is a shared-secret safeguard, not a cryptographic Safaricom signature. Use HTTPS, restrict callback ingress at the edge where feasible, and add independent reconciliation/monitoring before handling live customer funds. STK timestamps are generated in the Africa/Nairobi timezone.

### Initiate STK Push

Authenticated request:

`POST /api/mpesa/stk-push/`

```json
{ "phoneNumber": "254712345678", "amount": 100 }
```

The amount is whole KES. Response contains a payment reference and CheckoutRequestID. The customer must approve the prompt on their handset.

### Check payment status

Authenticated request:

`GET /api/mpesa/payments/{reference}/`

A payment remains `PENDING` until Daraja confirms the STK result and the callback is processed. A failed Daraja result marks it `FAILED`; missing or inconsistent amount/receipt metadata is held as `REVIEW`.

### Callback

Configure the public endpoint as `https://your-api.example.com/api/mpesa/callback/`. The service appends the configured callback token as a query parameter when initiating each STK Push. The callback endpoint is public to Safaricom but protected by that unguessable token.

## Authentication and wallet routes

All wallet and payment-status routes require `Authorization: Bearer <access-token>`.

| Method | Endpoint | Purpose |
| --- | --- | --- |
| POST | `/api/auth/register/` | Register |
| POST | `/api/auth/login/` | Login |
| POST | `/api/auth/refresh-token/` | Refresh access token |
| POST | `/api/wallet/` | Create wallet |
| GET | `/api/wallet/` | Read wallet and balance |
| PATCH | `/api/wallet/` | Change wallet passphrase |
| DELETE | `/api/wallet/` | Close zero-balance wallet |
| POST | `/api/wallet/withdraw/` | Withdraw |
| POST | `/api/wallet/transfer/` | Transfer to another wallet |
| GET | `/api/wallet/transactions/?page=1&limit=20` | Transaction history |
| POST | `/api/mpesa/stk-push/` | Initiate M-Pesa deposit |
| GET | `/api/mpesa/payments/{reference}/` | Check payment status |

Manual deposits remain disabled unless explicitly enabled for local development. Do not enable them in production.

## Deployment

Deploy as a Docker web service with a managed PostgreSQL database. Configure all secrets in the hosting provider, apply migrations during release/deploy, and use `/health` for liveness and `/ready` for the hosting provider's readiness/health-check path so database outages are detected.

## Remaining production requirements

- Safaricom production credentials, callback URL verification and monitoring of the scheduled `reconcile:mpesa` job and `REVIEW` payments
- Refresh-token rotation/revocation and persistent session management
- Automated PostgreSQL integration, concurrency and payment callback tests
- Audit logs, reconciliation, alerting, fraud controls, limits and KYC/AML compliance
