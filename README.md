# Wallet System API

A TypeScript, Express, Prisma and PostgreSQL wallet API. It supports user authentication, wallet lifecycle management, ledger-based balances, withdrawals, wallet-to-wallet transfers and paginated transaction history.

> **Financial safety:** this project is an API foundation, not a licensed payment institution. Before handling real customer funds, integrate a regulated payment provider, verify provider webhooks, add operational reconciliation and obtain the required legal/compliance reviews. Client-facing manual deposits are disabled by default.

## Stack

- Bun + TypeScript
- Express 4
- PostgreSQL + Prisma
- Argon2 password/passphrase hashing
- JWT access and refresh tokens
- Request validation and rate limiting

## Run locally

1. Copy `.env.sample` to `.env` and set strong, different JWT secrets.
2. Start PostgreSQL:

```bash
docker compose up -d
```

3. Install and generate Prisma Client:

```bash
bun install
bunx prisma generate
bunx prisma migrate deploy
```

4. Start the API:

```bash
bun run dev
```

The API listens on `http://localhost:3000`. Health check: `GET /health`.

## Environment

| Variable | Description |
| --- | --- |
| `DATABASE_URL` | PostgreSQL connection string |
| `PORT` | HTTP port (default 3000) |
| `JWT_ACCESS_KEY` | Strong secret for access tokens |
| `JWT_ACCESS_EXPIRY` | Access token lifetime (e.g. 10m) |
| `JWT_REFRESH_KEY` | Different strong secret for refresh tokens |
| `JWT_REFRESH_EXPIRY` | Refresh token lifetime (e.g. 7d) |
| `JWT_ISSUER` | JWT issuer |
| `ALLOW_MANUAL_DEPOSITS` | Must remain false in production; enables the development-only manual credit endpoint when true |

Never commit `.env` or production secrets. Use your hosting provider's secret manager.

## Authentication

All protected routes require `Authorization: Bearer <access-token>`.

### Register

`POST /api/auth/register/`

```json
{ "firstName": "Jane", "lastName": "Doe", "email": "jane@example.com", "password": "StrongPass1!" }
```

### Login

`POST /api/auth/login/`

```json
{ "email": "jane@example.com", "password": "StrongPass1!" }
```

### Refresh access token

`POST /api/auth/refresh-token/`

```json
{ "token": "<refresh-token>" }
```

## Wallet endpoints

| Method | Endpoint | Purpose |
| --- | --- | --- |
| POST | `/api/wallet/` | Create wallet (passphrase required, minimum 8 characters) |
| GET | `/api/wallet/` | Get own wallet and available ledger balance |
| PATCH | `/api/wallet/` | Change wallet passphrase |
| DELETE | `/api/wallet/` | Close wallet; only permitted with zero balance |
| POST | `/api/wallet/deposit/` | Development-only manual credit; disabled unless explicitly enabled |
| POST | `/api/wallet/withdraw/` | Withdraw after passphrase verification |
| POST | `/api/wallet/transfer/` | Transfer to another wallet address |
| GET | `/api/wallet/transactions/?page=1&limit=20` | Paginated transaction history |

### Create wallet

```json
{ "passphrase": "WalletPassphrase1!" }
```

### Withdraw

```json
{ "amount": 250.00, "passphrase": "WalletPassphrase1!" }
```

### Transfer

`POST /api/wallet/transfer/`

```json
{ "recipientAddress": "RECIPIENT_WALLET_ADDRESS", "amount": 125.50, "passphrase": "WalletPassphrase1!" }
```

Transfers create matching debit and credit ledger entries inside a serializable database transaction. Amounts are validated to a maximum of two decimal places. The API currently reports balances in KES.

## Deployment

Deploy the API as a Docker web service or Bun service with a managed PostgreSQL database. Set all environment variables in the hosting dashboard, use a persistent managed database, and configure the health-check path as `/health`. Run migrations during release/deploy, not while building the container.

## Important production work still required

- Payment-provider integration and signed, idempotent webhook processing for deposits
- Refresh-token rotation and revocation/session storage
- Audit log, reconciliation and alerting
- Automated integration/concurrency tests against PostgreSQL
- KYC/AML, fraud controls, limits and compliance appropriate to the operating jurisdiction
- Review monetary storage: the current legacy schema uses floating-point transaction amounts; migrate to fixed-precision decimal/minor units before processing real funds
