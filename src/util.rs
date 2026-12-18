use chrono::NaiveDateTime;
use rand::RngCore;
use rust_decimal::prelude::ToPrimitive;
use rust_decimal::Decimal;
use serde::Serializer;
use serde_json::Value;

/// `2026-12-07T12:34:56.789Z`, the format `JSON.stringify(Date)` produced.
pub fn iso(dt: &NaiveDateTime) -> String {
    dt.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string()
}

pub fn ser_iso<S: Serializer>(dt: &NaiveDateTime, s: S) -> Result<S::Ok, S::Error> {
    s.serialize_str(&iso(dt))
}

/// Amounts the original exposed as JS numbers (`100`, not `100.0`).
pub fn json_number(d: Decimal) -> Value {
    let d = d.normalize();
    if d.scale() == 0 {
        if let Some(i) = d.to_i64() {
            return Value::from(i);
        }
    }
    d.to_f64().map(Value::from).unwrap_or(Value::Null)
}

/// Amounts the original exposed as Prisma `Decimal` JSON, i.e. strings without
/// trailing zeros (`"100"`, `"10.5"`).
pub fn decimal_string(d: Decimal) -> String {
    d.normalize().to_string()
}

/// `crypto.randomBytes(n).toString("hex").toUpperCase()`
pub fn random_hex_upper(bytes: usize) -> String {
    let mut buf = vec![0u8; bytes];
    rand::rngs::OsRng.fill_bytes(&mut buf);
    hex::encode_upper(buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn number_and_string_formats() {
        assert_eq!(json_number(Decimal::new(10000, 2)), Value::from(100));
        assert_eq!(json_number(Decimal::new(1050, 2)), Value::from(10.5));
        assert_eq!(decimal_string(Decimal::new(10000, 2)), "100");
        assert_eq!(decimal_string(Decimal::new(1050, 2)), "10.5");
        assert_eq!(random_hex_upper(5).len(), 10);
    }

    #[test]
    fn iso_format_matches_js() {
        let dt = chrono::NaiveDate::from_ymd_opt(2026, 12, 7)
            .unwrap()
            .and_hms_milli_opt(12, 34, 56, 789)
            .unwrap();
        assert_eq!(iso(&dt), "2026-12-07T12:34:56.789Z");
    }
}
