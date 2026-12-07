import { describe, expect, test } from "bun:test";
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
