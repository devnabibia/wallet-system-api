ALTER TABLE "transactions"
  ALTER COLUMN "amount" TYPE DECIMAL(18,2)
  USING ROUND("amount"::numeric, 2);

ALTER TABLE "transactions"
  ALTER COLUMN "reference" TYPE VARCHAR(64);

DROP INDEX IF EXISTS "transactions_walletId_idx";
CREATE INDEX "transactions_walletId_createdAt_idx"
  ON "transactions"("walletId", "createdAt");

CREATE INDEX "transactions_reference_idx"
  ON "transactions"("reference");
