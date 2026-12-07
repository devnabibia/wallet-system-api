import * as crypto from "crypto";
import { Prisma, TransactionStatus, TransactionType } from "@prisma/client";
import { PrismaService } from "../../prisma/prisma.service";
import { HttpException } from "../exceptions/http.exception";
import { buildDarajaPassword, darajaTimestamp, normalizeKenyanPhone } from "../helpers/mpesa.helper";

type StkInput = { userId: string; phoneNumber: string; amount: number };

export class MpesaService {
  constructor(private readonly prisma: PrismaService = new PrismaService()) {}

  private config() {
    const required = ["MPESA_CONSUMER_KEY", "MPESA_CONSUMER_SECRET", "MPESA_SHORTCODE", "MPESA_PASSKEY", "MPESA_CALLBACK_URL", "MPESA_CALLBACK_TOKEN"];
    const missing = required.filter((key) => !process.env[key]);
    if (missing.length) throw new HttpException(503, "M-Pesa payments are not configured");
    return {
      baseUrl: process.env.MPESA_ENVIRONMENT === "production" ? "https://api.safaricom.co.ke" : "https://sandbox.safaricom.co.ke",
      key: process.env.MPESA_CONSUMER_KEY!, secret: process.env.MPESA_CONSUMER_SECRET!,
      shortcode: process.env.MPESA_SHORTCODE!, passkey: process.env.MPESA_PASSKEY!,
      callbackUrl: process.env.MPESA_CALLBACK_URL!, callbackToken: process.env.MPESA_CALLBACK_TOKEN!,
    };
  }

  private async queryStk(checkoutRequestId: string) {
    const c = this.config();
    const timestamp = darajaTimestamp();
    const token = await this.accessToken();
    const response = await fetch(c.baseUrl + "/mpesa/stkpushquery/v1/query", {
      method: "POST",
      headers: { Authorization: "Bearer " + token, "Content-Type": "application/json" },
      body: JSON.stringify({
        BusinessShortCode: c.shortcode,
        Password: buildDarajaPassword(c.shortcode, c.passkey, timestamp),
        Timestamp: timestamp,
        CheckoutRequestID: checkoutRequestId,
      }),
    });
    const result = await response.json() as {
      ResponseCode?: string; CheckoutRequestID?: string; ResultCode?: string | number;
      ResultDesc?: string; errorMessage?: string;
    };
    if (!response.ok || result.ResponseCode !== "0" || result.CheckoutRequestID !== checkoutRequestId) {
      throw new HttpException(502, result.errorMessage || result.ResultDesc || "Unable to verify M-Pesa transaction with Daraja");
    }
    return result;
  }

  private async accessToken() {
    const c = this.config();
    const auth = Buffer.from(c.key + ":" + c.secret).toString("base64");
    const response = await fetch(c.baseUrl + "/oauth/v1/generate?grant_type=client_credentials", { headers: { Authorization: "Basic " + auth } });
    if (!response.ok) throw new HttpException(502, "M-Pesa authentication failed");
    const data = await response.json() as { access_token?: string };
    if (!data.access_token) throw new HttpException(502, "M-Pesa did not return an access token");
    return data.access_token;
  }

  async initiate(input: StkInput) {
    if (!Number.isInteger(input.amount) || input.amount < 1 || input.amount > 250000) throw new HttpException(400, "M-Pesa amount must be a whole KES amount between 1 and 250000");
    const wallet = await this.prisma.wallet.findFirst({ where: { userId: input.userId, deletedAt: null } });
    if (!wallet) throw new HttpException(404, "wallet not found");
    const phone = normalizeKenyanPhone(input.phoneNumber);
    if (!phone) throw new HttpException(400, "use a valid Kenyan mobile number");
    const c = this.config();
    const timestamp = darajaTimestamp();
    const password = buildDarajaPassword(c.shortcode, c.passkey, timestamp);
    const reference = crypto.randomBytes(16).toString("hex").toUpperCase();
    const payment = await this.prisma.mpesaPayment.create({ data: { walletId: wallet.id, reference, phoneNumber: phone, amount: new Prisma.Decimal(input.amount), status: "PENDING" } });
    let token: string;
    try {
      // Authentication happens before an STK request is submitted. If it fails,
      // we know no customer prompt was sent, so this payment is safely FAILED.
      token = await this.accessToken();
    } catch (error) {
      await this.prisma.mpesaPayment.update({
        where: { id: payment.id },
        data: { status: "FAILED", resultDescription: "Daraja authentication failed before STK submission" },
      });
      throw error;
    }

    let result: { ResponseCode?: string; ResponseDescription?: string; MerchantRequestID?: string; CheckoutRequestID?: string; errorMessage?: string };
    try {
      const response = await fetch(c.baseUrl + "/mpesa/stkpush/v1/processrequest", {
        method: "POST", headers: { Authorization: "Bearer " + token, "Content-Type": "application/json" },
        body: JSON.stringify({
          BusinessShortCode: c.shortcode, Password: password, Timestamp: timestamp,
          TransactionType: "CustomerPayBillOnline", Amount: input.amount, PartyA: phone,
          PartyB: c.shortcode, PhoneNumber: phone,
          CallBackURL: c.callbackUrl + (c.callbackUrl.includes("?") ? "&" : "?") + "token=" + encodeURIComponent(c.callbackToken),
          AccountReference: reference.slice(0, 12), TransactionDesc: "Wallet deposit",
        }),
      });
      result = await response.json() as typeof result;
      if (!response.ok || result.ResponseCode !== "0" || !result.CheckoutRequestID) {
        await this.prisma.mpesaPayment.update({
          where: { id: payment.id },
          data: { status: "FAILED", resultDescription: String(result.errorMessage || result.ResponseDescription || "STK Push was rejected").slice(0, 500) },
        });
        throw new HttpException(502, result.errorMessage || result.ResponseDescription || "STK Push was rejected");
      }
    } catch (error) {
      if (error instanceof HttpException) throw error;
      // A transport failure is ambiguous: Safaricom may have accepted the
      // request even though this API did not receive its response.
      await this.prisma.mpesaPayment.update({
        where: { id: payment.id },
        data: { status: "REVIEW", resultDescription: "STK initiation outcome is unknown; check Daraja before retrying" },
      }).catch(() => undefined);
      throw new HttpException(502, "Unable to confirm whether Safaricom accepted the STK request; payment is under review");
    }

    try {
      await this.prisma.mpesaPayment.update({
        where: { id: payment.id },
        data: { merchantRequestId: result.MerchantRequestID, checkoutRequestId: result.CheckoutRequestID },
      });
    } catch {
      await this.prisma.mpesaPayment.update({
        where: { id: payment.id },
        data: { status: "REVIEW", resultDescription: "Safaricom accepted STK request but request identifiers could not be saved; manual reconciliation required" },
      }).catch(() => undefined);
      throw new HttpException(503, "Safaricom accepted the request but its identifiers could not be saved; payment requires review");
    }
    return { reference, checkoutRequestId: result.CheckoutRequestID, message: result.ResponseDescription || "STK prompt sent. Complete payment on your phone.", status: "PENDING" };
  }

  async callback(token: unknown, body: any) {
    const expected = this.config().callbackToken;
    const supplied = typeof token === "string" ? token : "";
    const a = Buffer.from(supplied), b = Buffer.from(expected);
    if (a.length !== b.length || !crypto.timingSafeEqual(a, b)) throw new HttpException(401, "unauthorized callback");
    const stk = body?.Body?.stkCallback;
    if (!stk?.CheckoutRequestID || typeof stk.ResultCode !== "number") throw new HttpException(400, "invalid M-Pesa callback");
    const payment = await this.prisma.mpesaPayment.findUnique({ where: { checkoutRequestId: stk.CheckoutRequestID } });
    if (!payment || !["PENDING", "REVIEW"].includes(payment.status)) return { ResultCode: 0, ResultDesc: "Callback already processed or payment not found" };
    // Never trust callback success or failure metadata alone. Confirm this exact
    // CheckoutRequestID with Daraja before processing the callback.
    let verification: { ResultCode?: string | number; ResultDesc?: string };
    try {
      verification = await this.queryStk(stk.CheckoutRequestID);
    } catch {
      // Leave it pending so a retry or reconciliation can verify it later.
      return { ResultCode: 0, ResultDesc: "Verification temporarily unavailable; callback may be retried" };
    }
    if (verification.ResultCode === undefined || verification.ResultCode === null) {
      return { ResultCode: 0, ResultDesc: "Daraja has not returned a final payment result" };
    }
    if (String(verification.ResultCode) !== "0") {
      await this.prisma.mpesaPayment.update({
        where: { id: payment.id, status: { in: ["PENDING", "REVIEW"] } },
        data: { status: "FAILED", resultDescription: String(verification.ResultDesc || "Daraja reports payment was not completed").slice(0, 500) },
      });
      return { ResultCode: 0, ResultDesc: "Accepted" };
    }

    const items = stk.CallbackMetadata?.Item || [];
    const value = (name: string) => items.find((item: any) => item.Name === name)?.Value;
    const paidAmount = Number(value("Amount"));
    const receipt = value("MpesaReceiptNumber");
    if (!receipt || !Number.isFinite(paidAmount) || paidAmount !== Number(payment.amount)) {
      await this.prisma.mpesaPayment.update({ where: { id: payment.id, status: { in: ["PENDING", "REVIEW"] } }, data: { status: "REVIEW", resultDescription: "Daraja confirmed success but callback amount or receipt was missing or mismatched" } });
      return { ResultCode: 0, ResultDesc: "Accepted for review" };
    }
    try {
      await this.prisma.$transaction(async (tx) => {
        const current = await tx.mpesaPayment.findUnique({ where: { id: payment.id } });
        if (!current || !["PENDING", "REVIEW"].includes(current.status)) return;
        await tx.transaction.create({ data: { walletId: current.walletId, reference: current.reference, amount: current.amount, type: TransactionType.CREDIT, status: TransactionStatus.SUCCESSFUL } });
        await tx.mpesaPayment.update({ where: { id: current.id }, data: { status: "SUCCESSFUL", mpesaReceiptNumber: String(receipt), resultDescription: String(stk.ResultDesc || "Success").slice(0, 500) } });
      }, { isolationLevel: Prisma.TransactionIsolationLevel.Serializable });
    } catch (error) {
      if (error instanceof Prisma.PrismaClientKnownRequestError && error.code === "P2002") {
        const settled = await this.prisma.mpesaPayment.findUnique({ where: { id: payment.id }, select: { status: true } });
        if (settled?.status !== "SUCCESSFUL") throw error;
      } else {
        throw error;
      }
    }
    return { ResultCode: 0, ResultDesc: "Accepted" };
  }


  /**
   * Run from a scheduled job (for example, every 5 minutes). Query-only success
   * cannot safely credit a wallet because STK Push Query does not provide the
   * receipt metadata used by the ledger; it is moved to REVIEW until the
   * callback supplies and validates that metadata.
   */
  async reconcilePendingPayments(limit = 100) {
    const pending = await this.prisma.mpesaPayment.findMany({
      where: { status: "PENDING", checkoutRequestId: { not: null } },
      orderBy: { createdAt: "asc" },
      take: Math.min(Math.max(Math.trunc(limit), 1), 500),
      select: { id: true, checkoutRequestId: true },
    });
    const summary = { checked: 0, failed: 0, needsReview: 0, stillPending: 0, errors: 0 };
    for (const payment of pending) {
      if (!payment.checkoutRequestId) continue;
      summary.checked++;
      try {
        const result = await this.queryStk(payment.checkoutRequestId);
        if (result.ResultCode === undefined || result.ResultCode === null) {
          summary.stillPending++;
          continue;
        }
        if (String(result.ResultCode) !== "0") {
          const updated = await this.prisma.mpesaPayment.updateMany({
            where: { id: payment.id, status: "PENDING" },
            data: { status: "FAILED", resultDescription: String(result.ResultDesc || "Daraja reports payment was not completed").slice(0, 500) },
          });
          if (updated.count) summary.failed++;
        } else {
          const updated = await this.prisma.mpesaPayment.updateMany({
            where: { id: payment.id, status: "PENDING" },
            data: { status: "REVIEW", resultDescription: "Daraja confirms payment success; awaiting callback receipt metadata" },
          });
          if (updated.count) summary.needsReview++;
        }
      } catch {
        summary.errors++;
      }
    }
    return summary;
  }

  async disconnect() {
    await this.prisma.$disconnect();
  }

  async status(userId: string, reference: string) {
    const payment = await this.prisma.mpesaPayment.findFirst({ where: { reference, wallet: { userId } }, select: { reference: true, amount: true, phoneNumber: true, status: true, mpesaReceiptNumber: true, resultDescription: true, createdAt: true } });
    if (!payment) throw new HttpException(404, "payment not found");
    return { ...payment, amount: Number(payment.amount), currency: "KES" };
  }
}
