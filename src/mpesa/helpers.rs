use base64::Engine;
use chrono::{DateTime, FixedOffset, Utc};

/// `0712…`, `+254712…`, `254712…` → `254712…`; `None` if not a Kenyan mobile.
pub fn normalize_kenyan_phone(phone: &str) -> Option<String> {
    let compact = phone.strip_prefix('+').unwrap_or(phone);
    let normalized = match compact.strip_prefix('0') {
        Some(rest) => format!("254{rest}"),
        None => compact.to_string(),
    };
    let b = normalized.as_bytes();
    let ok = normalized.starts_with("254")
        && b.len() == 12
        && (b[3] == b'1' || b[3] == b'7')
        && b[4..].iter().all(u8::is_ascii_digit);
    ok.then_some(normalized)
}

/// `YYYYMMDDHHmmss` in Africa/Nairobi. Kenya has been fixed at UTC+3 with no
/// daylight saving for decades, so a fixed offset avoids a timezone database.
pub fn daraja_timestamp(date: DateTime<Utc>) -> String {
    let eat = FixedOffset::east_opt(3 * 3600).expect("valid offset");
    date.with_timezone(&eat).format("%Y%m%d%H%M%S").to_string()
}

pub fn build_daraja_password(shortcode: &str, passkey: &str, timestamp: &str) -> String {
    base64::engine::general_purpose::STANDARD.encode(format!("{shortcode}{passkey}{timestamp}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::Engine;

    #[test]
    fn normalizes_valid_numbers() {
        for (input, expected) in [
            ("0712345678", "254712345678"),
            ("0112345678", "254112345678"),
            ("254712345678", "254712345678"),
            ("+254112345678", "254112345678"),
        ] {
            assert_eq!(normalize_kenyan_phone(input).as_deref(), Some(expected), "{input}");
        }
    }

    #[test]
    fn rejects_invalid_numbers() {
        for input in [
            "070123456",
            "254612345678",
            "1234567890",
            "25471234567890",
            "٠٧١٢٣٤٥٦٧٨",
            "",
        ] {
            assert_eq!(normalize_kenyan_phone(input), None, "{input}");
        }
    }

    #[test]
    fn formats_timestamp_in_nairobi_time() {
        let dt = DateTime::parse_from_rfc3339("2026-12-07T12:34:56.000Z")
            .unwrap()
            .with_timezone(&Utc);
        assert_eq!(daraja_timestamp(dt), "20261207153456");
    }

    #[test]
    fn builds_password() {
        let actual = build_daraja_password("174379", "secret", "20261207153456");
        let decoded = base64::engine::general_purpose::STANDARD.decode(actual).unwrap();
        assert_eq!(String::from_utf8(decoded).unwrap(), "174379secret20261207153456");
    }
}
