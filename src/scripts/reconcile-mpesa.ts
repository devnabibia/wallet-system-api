import { MpesaService } from "../services/mpesa.service";

const service = new MpesaService();

try {
  const summary = await service.reconcilePendingPayments(Number(process.env.MPESA_RECONCILE_BATCH_SIZE || 100));
  console.log(JSON.stringify({ task: "mpesa-reconciliation", ...summary }));
  if (summary.errors > 0) process.exitCode = 1;
} catch (error) {
  console.error("M-Pesa reconciliation failed", error);
  process.exitCode = 1;
} finally {
  await service.disconnect();
}
