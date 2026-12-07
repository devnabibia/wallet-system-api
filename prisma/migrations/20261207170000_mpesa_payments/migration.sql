CREATE TYPE "MpesaPaymentStatus" AS ENUM ('PENDING', 'SUCCESSFUL', 'FAILED', 'REVIEW');

CREATE TABLE "mpesa_payments" (
  "id" UUID NOT NULL,
  "createdAt" TIMESTAMP(3) NOT NULL DEFAULT CURRENT_TIMESTAMP,
  "updatedAt" TIMESTAMP(3) NOT NULL,
  "walletId" UUID NOT NULL,
  "reference" VARCHAR(64) NOT NULL,
  "phoneNumber" VARCHAR(15) NOT NULL,
  "amount" DECIMAL(18,2) NOT NULL,
  "status" "MpesaPaymentStatus" NOT NULL DEFAULT 'PENDING',
  "merchantRequestId" VARCHAR(100),
  "checkoutRequestId" VARCHAR(100),
  "mpesaReceiptNumber" VARCHAR(30),
  "resultDescription" VARCHAR(500),
  CONSTRAINT "mpesa_payments_pkey" PRIMARY KEY ("id"),
  CONSTRAINT "mpesa_payments_walletId_fkey" FOREIGN KEY ("walletId") REFERENCES "wallets"("id") ON DELETE RESTRICT ON UPDATE CASCADE
);

CREATE UNIQUE INDEX "mpesa_payments_reference_key" ON "mpesa_payments"("reference");
CREATE UNIQUE INDEX "mpesa_payments_checkoutRequestId_key" ON "mpesa_payments"("checkoutRequestId");
CREATE UNIQUE INDEX "mpesa_payments_mpesaReceiptNumber_key" ON "mpesa_payments"("mpesaReceiptNumber");
CREATE INDEX "mpesa_payments_walletId_createdAt_idx" ON "mpesa_payments"("walletId", "createdAt");
