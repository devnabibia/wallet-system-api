-- Final-state schema, equivalent to the Prisma migrations of the original
-- TypeScript service. Every statement is idempotent so this migration is also a
-- safe no-op against a database that Prisma already migrated.

DO $$ BEGIN
  CREATE TYPE "TransactionType" AS ENUM ('DEBIT', 'CREDIT');
EXCEPTION WHEN duplicate_object THEN NULL; END $$;

DO $$ BEGIN
  CREATE TYPE "TransactionStatus" AS ENUM ('PENDING', 'SUCCESSFUL', 'FAILED');
EXCEPTION WHEN duplicate_object THEN NULL; END $$;

DO $$ BEGIN
  CREATE TYPE "MpesaPaymentStatus" AS ENUM ('PENDING', 'SUCCESSFUL', 'FAILED', 'REVIEW');
EXCEPTION WHEN duplicate_object THEN NULL; END $$;

CREATE TABLE IF NOT EXISTS "users" (
  "id"        UUID NOT NULL,
  "createdAt" TIMESTAMP(3) NOT NULL DEFAULT CURRENT_TIMESTAMP,
  "updatedAt" TIMESTAMP(3) NOT NULL,
  "deletedAt" TIMESTAMP(3),
  "firstName" VARCHAR(100),
  "lastName"  VARCHAR(100),
  "email"     VARCHAR(100) NOT NULL,
  "password"  TEXT NOT NULL,
  CONSTRAINT "users_pkey" PRIMARY KEY ("id")
);

CREATE TABLE IF NOT EXISTS "wallets" (
  "id"         UUID NOT NULL,
  "createdAt"  TIMESTAMP(3) NOT NULL DEFAULT CURRENT_TIMESTAMP,
  "updatedAt"  TIMESTAMP(3) NOT NULL,
  "deletedAt"  TIMESTAMP(3),
  "userId"     UUID NOT NULL,
  "address"    VARCHAR(20) NOT NULL,
  "passphrase" TEXT NOT NULL,
  CONSTRAINT "wallets_pkey" PRIMARY KEY ("id"),
  CONSTRAINT "wallets_userId_fkey" FOREIGN KEY ("userId") REFERENCES "users"("id") ON DELETE RESTRICT ON UPDATE CASCADE
);

CREATE TABLE IF NOT EXISTS "transactions" (
  "id"        UUID NOT NULL,
  "createdAt" TIMESTAMP(3) NOT NULL DEFAULT CURRENT_TIMESTAMP,
  "updatedAt" TIMESTAMP(3) NOT NULL,
  "deletedAt" TIMESTAMP(3),
  "walletId"  UUID NOT NULL,
  "amount"    DECIMAL(18,2) NOT NULL,
  "reference" VARCHAR(64) NOT NULL,
  "type"      "TransactionType" NOT NULL,
  "status"    "TransactionStatus" NOT NULL DEFAULT 'PENDING',
  CONSTRAINT "transactions_pkey" PRIMARY KEY ("id"),
  CONSTRAINT "transactions_walletId_fkey" FOREIGN KEY ("walletId") REFERENCES "wallets"("id") ON DELETE RESTRICT ON UPDATE CASCADE
);

CREATE TABLE IF NOT EXISTS "mpesa_payments" (
  "id"                 UUID NOT NULL,
  "createdAt"          TIMESTAMP(3) NOT NULL DEFAULT CURRENT_TIMESTAMP,
  "updatedAt"          TIMESTAMP(3) NOT NULL,
  "walletId"           UUID NOT NULL,
  "reference"          VARCHAR(64) NOT NULL,
  "phoneNumber"        VARCHAR(15) NOT NULL,
  "amount"             DECIMAL(18,2) NOT NULL,
  "status"             "MpesaPaymentStatus" NOT NULL DEFAULT 'PENDING',
  "merchantRequestId"  VARCHAR(100),
  "checkoutRequestId"  VARCHAR(100),
  "mpesaReceiptNumber" VARCHAR(30),
  "resultDescription"  VARCHAR(500),
  CONSTRAINT "mpesa_payments_pkey" PRIMARY KEY ("id"),
  CONSTRAINT "mpesa_payments_walletId_fkey" FOREIGN KEY ("walletId") REFERENCES "wallets"("id") ON DELETE RESTRICT ON UPDATE CASCADE
);

CREATE UNIQUE INDEX IF NOT EXISTS "users_email_key" ON "users"("email");
CREATE UNIQUE INDEX IF NOT EXISTS "wallets_userId_key" ON "wallets"("userId");
CREATE INDEX IF NOT EXISTS "wallets_userId_idx" ON "wallets"("userId");
CREATE INDEX IF NOT EXISTS "transactions_walletId_createdAt_idx" ON "transactions"("walletId", "createdAt");
CREATE INDEX IF NOT EXISTS "transactions_reference_idx" ON "transactions"("reference");
CREATE UNIQUE INDEX IF NOT EXISTS "transactions_walletId_reference_key" ON "transactions"("walletId", "reference");
CREATE UNIQUE INDEX IF NOT EXISTS "mpesa_payments_reference_key" ON "mpesa_payments"("reference");
CREATE UNIQUE INDEX IF NOT EXISTS "mpesa_payments_checkoutRequestId_key" ON "mpesa_payments"("checkoutRequestId");
CREATE UNIQUE INDEX IF NOT EXISTS "mpesa_payments_mpesaReceiptNumber_key" ON "mpesa_payments"("mpesaReceiptNumber");
CREATE INDEX IF NOT EXISTS "mpesa_payments_walletId_createdAt_idx" ON "mpesa_payments"("walletId", "createdAt");
