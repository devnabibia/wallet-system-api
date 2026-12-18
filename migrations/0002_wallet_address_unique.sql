-- Wallet addresses are 40 random bits; make collisions impossible rather than
-- merely unlikely. If an existing database already contains duplicates the index
-- is skipped (with a warning) instead of failing the deploy: resolve them, then
-- run: CREATE UNIQUE INDEX "wallets_address_key" ON "wallets"("address");
DO $$
BEGIN
  IF EXISTS (SELECT 1 FROM "wallets" GROUP BY "address" HAVING COUNT(*) > 1) THEN
    RAISE WARNING 'duplicate wallet addresses found; skipping unique index wallets_address_key';
  ELSE
    CREATE UNIQUE INDEX IF NOT EXISTS "wallets_address_key" ON "wallets"("address");
  END IF;
END $$;
