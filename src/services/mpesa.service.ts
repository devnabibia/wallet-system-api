import * as crypto from "crypto";
import { Prisma, TransactionStatus, TransactionType } from "@prisma/client";
import { PrismaService } from "../../prisma/prisma.service";
import { HttpException } from "../exceptions/http.exception";

type StkInput = { userId: string; phoneNumber: string; amount: number };

export class MpesaService {
  private readonly prisma = new PrismaService();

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

  private timestamp() {
    const parts = new Intl.DateTimeFormat("en-GB", {
      timeZone: "Africa/Nairobi", year: "numeric", month: "2-digit", day: "2-digit",
      hour: "2-digit", minute: "2-digit", second: "2-digit", hourCycle: "h23",
    }).formatToParts(new Date());
    const part = (type: string) => parts.find((item) => item.type === type)?.value || "";
    return part("year") + part("month") + part("day") + part("hour") + part("minute") + part("second");
  }

  private stkPassword(shortcode: string, passkey: string, timestamp: string) {
    return Buffer.from(shortcode + passkey + timestamp).toString("base64");
  }

  private async queryStk(checkoutRequestId: string) {
    const c = this.config();
    const timestamp = this.timestamp();
    const token = await this.accessToken();
    const response = await fetch(c.baseUrl + "/mpesa/stkpushquery/v1/query", {
      method: "POST",
      headers: { Authorization: "Bearer " + token, "Content-Type": "application/json" },
      body: JSON.stringify({
        BusinessShortCode: c.shortcode,
        Password: this.stkPassword(c.shortcode, c.passkey, timestamp),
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
    const phone = input.phoneNumber.replace(/^\+/, "").replace(/^0/, "254");
    if (!/^254[17]\d{8}$/.test(phone)) throw new HttpException(400, "use a valid Kenyan mobile number");
    const c = this.config();
    const timestamp = new Date().toISOString().replace(/[-:TZ.]/g, "").slice(0, 14);
    const password = Buffer.from(c.shortcode + c.passkey + timestamp).toString("base64");
    const reference = crypto.randomBytes(16).toString("hex").toUpperCase();
    const payment = await this.prisma.mpesaPayment.create({ data: { walletId: wallet.id, reference, phoneNumber: phone, amount: new Prisma.Decimal(input.amount), status: "PENDING" } });
    try {
      const token = await this.accessToken();
      const response = await fetch(c.baseUrl + "/mpesa/stkpush/v1/processrequest", {
        method: "POST", headers: { Authorization: "Bearer " + token, "Content-Type": "application/json" },
        body: JSON.stringify({
          BusinessShortCode: c.shortcode, Password: password, Timestamp: timestamp,
          TransactionType: "CustomerPayBillOnline", Amount: input.amount, PartyA: phone,
          PartyB: c.shortcode, PhoneNumber: phone, CallBackURL: c.callbackUrl + (c.callbackUrl.includes("?") ? "&" : "?") + "token=" + encodeURIComponent(c.callbackToken),
          AccountReference: reference.slice(0, 12), TransactionDesc: "Wallet deposit",
        }),
      });
      const result = await response.json() as { ResponseCode?: string; ResponseDescription?: string; MerchantRequestID?: string; CheckoutRequestID?: string; errorMessage?: string };
      if (!response.ok || result.ResponseCode !== "0" || !result.CheckoutRequestID) throw new Error(result.errorMessage || result.ResponseDescription || "STK Push was rejected");
      await this.prisma.mpesaPayment.update({ where: { id: payment.id }, data: { merchantRequestId: result.MerchantRequestID, checkoutRequestId: result.CheckoutRequestID } });
      return { reference, checkoutRequestId: result.CheckoutRequestID, message: result.ResponseDescription || "STK prompt sent. Complete payment on your phone.", status: "PENDING" };
    } catch (error) {
      await this.prisma.mpesaPayment.update({ where: { id: payment.id }, data: { status: "FAILED" } });
      if (error instanceof HttpException) throw error;
      throw new HttpException(502, error instanceof Error ? error.message : "Unable to initiate M-Pesa payment");
    }
  }

  async callback(token: unknown, body: any) {
    const expected = this.config().callbackToken;
    const supplied = typeof token === "string" ? token : "";
    const a = Buffer.from(supplied), b = Buffer.from(expected);
    if (a.length !== b.length || !crypto.timingSafeEqual(a, b)) throw new HttpException(401, "unauthorized callback");
    const stk = body?.Body?.stkCallback;
    if (!stk?.CheckoutRequestID || typeof stk.ResultCode !== "number") throw new HttpException(400, "invalid M-Pesa callback");
    const payment = await this.prisma.mpesaPayment.findUnique({ where: { checkoutRequestId: stk.CheckoutRequestID } });
    if (!payment || payment.status !== "PENDING") return { ResultCode: 0, ResultDesc: "Callback already processed or payment not found" };
    if (stk.ResultCode !== 0) {
      await this.prisma.mpesaPayment.update({ where: { id: payment.id }, data: { status: "FAILED", resultDescription: String(stk.ResultDesc || "Payment failed").slice(0, 500) } });
      return { ResultCode: 0, ResultDesc: "Accepted" };
    }
    // Never credit a wallet from callback metadata alone. Confirm this exact
    // CheckoutRequestID with Daraja before processing the callback.
    let verification: { ResultCode?: string | number; ResultDesc?: string };
    try {
      verification = await this.queryStk(stk.CheckoutRequestID);
    } catch {
      // Leave it pending so a retry or reconciliation can verify it later.
      return { ResultCode: 0, ResultDesc: "Verification temporarily unavailable; callback may be retried" };
    }
    if (String(verification.ResultCode) !== "0") {
      if (verification.ResultCode !== undefined && verification.ResultCode !== null) {
        await this.prisma.mpesaPayment.update({
          where: { id: payment.id },
          data: { status: "FAILED", resultDescription: String(verification.ResultDesc || "Daraja reports payment was not completed").slice(0, 500) },
        });
      }
      return { ResultCode: 0, ResultDesc: "Daraja has not confirmed a successful payment" };
    }

    const items = stk.CallbackMetadata?.Item || [];
    const value = (name: string) => items.find((item: any) => item.Name === name)?.Value;
    const paidAmount = Number(value("Amount"));
    const receipt = value("MpesaReceiptNumber");
    if (!receipt || !Number.isFinite(paidAmount) || paidAmount !== Number(payment.amount)) {
      await this.prisma.mpesaPayment.update({ where: { id: payment.id }, data: { status: "REVIEW", resultDescription: "Daraja confirmed success but callback amount or receipt was missing or mismatched" } });
      return { ResultCode: 0, ResultDesc: "Accepted for review" };
    }
    try {
      await this.prisma.$transaction(async (tx) => {
        const current = await tx.mpesaPayment.findUnique({ where: { id: payment.id } });
        if (!current || current.status !== "PENDING") return;
        await tx.transaction.create({ data: { walletId: current.walletId, reference: current.reference, amount: current.amount, type: TransactionType.CREDIT, status: TransactionStatus.SUCCESSFUL } });
        await tx.mpesaPayment.update({ where: { id: current.id }, data: { status: "SUCCESSFUL", mpesaReceiptNumber: String(receipt), resultDescription: String(stk.ResultDesc || "Success").slice(0, 500) } });
      }, { isolationLevel: Prisma.TransactionIsolationLevel.Serializable });
    } catch (error) {
      if (!(error instanceof Prisma.PrismaClientKnownRequestError && error.code === "P2002")) throw error;
    }
    return { ResultCode: 0, ResultDesc: "Accepted" };
  }

  async status(userId: string, reference: string) {
    const payment = await this.prisma.mpesaPayment.findFirst({ where: { reference, wallet: { userId } }, select: { reference: true, amount: true, phoneNumber: true, status: true, mpesaReceiptNumber: true, resultDescription: true, createdAt: true } });
    if (!payment) throw new HttpException(404, "payment not found");
    return { ...payment, amount: Number(payment.amount), currency: "KES" };
  }
}
