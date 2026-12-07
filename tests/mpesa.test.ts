import { afterEach, describe, expect, test } from "bun:test";
import { MpesaService } from "../src/services/mpesa.service";
import { darajaTimestamp, normalizeKenyanPhone, buildDarajaPassword } from "../src/helpers/mpesa.helper";
import { validate } from "class-validator";
import { MpesaStkPushDto } from "../src/dto/mpesa.dto";

describe("M-Pesa helpers", () => {
  test.each([
    ["0712345678", "254712345678"],
    ["0112345678", "254112345678"],
    ["254712345678", "254712345678"],
    ["+254112345678", "254112345678"],
  ])("normalizes %s", (input, expected) => {
    expect(normalizeKenyanPhone(input)).toBe(expected);
  });

  test.each(["070123456", "254612345678", "1234567890", "25471234567890"])(
    "rejects invalid phone %s",
    (input) => expect(normalizeKenyanPhone(input)).toBeNull(),
  );

  test("formats Daraja timestamp in Nairobi time", () => {
    expect(darajaTimestamp(new Date("2026-12-07T12:34:56.000Z"))).toBe("20261207153456");
  });

  test("builds the Daraja password from shortcode, passkey and timestamp", () => {
    const actual = buildDarajaPassword("174379", "secret", "20261207153456");
    expect(Buffer.from(actual, "base64").toString()).toBe("174379secret20261207153456");
  });
});

describe("M-Pesa STK request validation", () => {
  test("accepts Kenyan mobile numbers and whole KES amounts", async () => {
    const dto = Object.assign(new MpesaStkPushDto(), { phoneNumber: "0712345678", amount: 100 });
    expect(await validate(dto)).toHaveLength(0);
  });

  test.each([0, -1, 250001, 10.5])("rejects invalid amount %s", async (amount) => {
    const dto = Object.assign(new MpesaStkPushDto(), { phoneNumber: "0712345678", amount });
    expect(await validate(dto)).not.toHaveLength(0);
  });

  test("rejects invalid Kenyan phone number", async () => {
    const dto = Object.assign(new MpesaStkPushDto(), { phoneNumber: "0612345678", amount: 100 });
    expect(await validate(dto)).not.toHaveLength(0);
  });
});


describe("M-Pesa callback processing", () => {
  const originalFetch = globalThis.fetch;
  const originalEnv = { ...process.env };

  afterEach(() => {
    globalThis.fetch = originalFetch;
    process.env = { ...originalEnv };
  });

  function configureDaraja() {
    process.env.MPESA_ENVIRONMENT = "sandbox";
    process.env.MPESA_CONSUMER_KEY = "test-key";
    process.env.MPESA_CONSUMER_SECRET = "test-secret";
    process.env.MPESA_SHORTCODE = "174379";
    process.env.MPESA_PASSKEY = "test-passkey";
    process.env.MPESA_CALLBACK_URL = "https://example.test/api/mpesa/callback/";
    process.env.MPESA_CALLBACK_TOKEN = "a-long-test-callback-token";
  }

  test("rejects an invalid callback token before querying the database", async () => {
    configureDaraja();
    let databaseRead = false;
    const fakePrisma = {
      mpesaPayment: { findUnique: async () => { databaseRead = true; return null; } },
    };
    const service = new MpesaService(fakePrisma as any);
    await expect(service.callback("wrong-token", {})).rejects.toThrow("unauthorized callback");
    expect(databaseRead).toBe(false);
  });

  test("does not credit a wallet twice for an already successful callback", async () => {
    configureDaraja();
    let providerCalls = 0;
    globalThis.fetch = (async () => {
      providerCalls++;
      throw new Error("should not contact Daraja for a settled payment");
    }) as typeof fetch;
    const fakePrisma = {
      mpesaPayment: {
        findUnique: async () => ({ id: "payment-1", status: "SUCCESSFUL" }),
      },
    };
    const service = new MpesaService(fakePrisma as any);
    const result = await service.callback("a-long-test-callback-token", {
      Body: { stkCallback: { CheckoutRequestID: "ws_CO_test", ResultCode: 0 } },
    });
    expect(result.ResultCode).toBe(0);
    expect(providerCalls).toBe(0);
  });



  test("marks payment failed when Daraja authentication fails before STK submission", async () => {
    configureDaraja();
    globalThis.fetch = (async () => new Response("unauthorized", { status: 401 })) as typeof fetch;
    const updates: any[] = [];
    const fakePrisma = {
      wallet: { findFirst: async () => ({ id: "wallet-1" }) },
      mpesaPayment: {
        create: async () => ({ id: "payment-1" }),
        update: async (args: any) => { updates.push(args.data); return {}; },
      },
    };
    const service = new MpesaService(fakePrisma as any);
    await expect(service.initiate({ userId: "user-1", phoneNumber: "0712345678", amount: 100 })).rejects.toThrow("M-Pesa authentication failed");
    expect(updates.at(-1).status).toBe("FAILED");
  });

  test("places an ambiguous STK network failure under review instead of marking it failed", async () => {
    configureDaraja();
    let calls = 0;
    globalThis.fetch = (async () => {
      calls++;
      if (calls === 1) return new Response(JSON.stringify({ access_token: "test-access-token" }), { status: 200 });
      throw new Error("socket timeout");
    }) as typeof fetch;
    const updates: any[] = [];
    const fakePrisma = {
      wallet: { findFirst: async () => ({ id: "wallet-1" }) },
      mpesaPayment: {
        create: async () => ({ id: "payment-1" }),
        update: async (args: any) => { updates.push(args.data); return {}; },
      },
    };
    const service = new MpesaService(fakePrisma as any);
    await expect(service.initiate({ userId: "user-1", phoneNumber: "0712345678", amount: 100 })).rejects.toThrow("under review");
    expect(updates.at(-1).status).toBe("REVIEW");
    expect(updates.at(-1).status).not.toBe("FAILED");
  });

  test("does not credit when Daraja query verification fails", async () => {
    configureDaraja();
    let ledgerWrites = 0;
    globalThis.fetch = (async (url: string | URL | Request) => {
      if (String(url).includes("/oauth/")) {
        return new Response(JSON.stringify({ access_token: "test-access-token" }), { status: 200 });
      }
      return new Response(JSON.stringify({ ResponseCode: "1", CheckoutRequestID: "ws_CO_test", errorMessage: "not verified" }), { status: 400 });
    }) as typeof fetch;
    const fakePrisma = {
      mpesaPayment: {
        findUnique: async () => ({ id: "payment-1", walletId: "wallet-1", reference: "REF1", amount: 100, status: "PENDING" }),
      },
      transaction: { create: async () => { ledgerWrites++; } },
    };
    const service = new MpesaService(fakePrisma as any);
    const result = await service.callback("a-long-test-callback-token", {
      Body: { stkCallback: { CheckoutRequestID: "ws_CO_test", ResultCode: 0, CallbackMetadata: { Item: [{ Name: "Amount", Value: 100 }, { Name: "MpesaReceiptNumber", Value: "QWE123" }] } } },
    });
    expect(result.ResultDesc).toContain("Verification temporarily unavailable");
    expect(ledgerWrites).toBe(0);
  });
});
