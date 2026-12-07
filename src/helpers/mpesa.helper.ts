export function normalizeKenyanPhone(phoneNumber: string): string | null {
  const compact = phoneNumber.replace(/^\\+/, "");
  const normalized = compact.startsWith("0") ? "254" + compact.slice(1) : compact;
  return /^254[17]\\d{8}$/.test(normalized) ? normalized : null;
}

export function darajaTimestamp(date: Date = new Date()): string {
  const parts = new Intl.DateTimeFormat("en-GB", {
    timeZone: "Africa/Nairobi",
    year: "numeric",
    month: "2-digit",
    day: "2-digit",
    hour: "2-digit",
    minute: "2-digit",
    second: "2-digit",
    hourCycle: "h23",
  }).formatToParts(date);
  const part = (type: string) => parts.find((item) => item.type === type)?.value || "";
  return part("year") + part("month") + part("day") + part("hour") + part("minute") + part("second");
}

export function buildDarajaPassword(shortcode: string, passkey: string, timestamp: string): string {
  return Buffer.from(shortcode + passkey + timestamp).toString("base64");
}
