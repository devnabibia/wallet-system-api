//! Request-body validation that mirrors the original `class-validator` DTOs:
//! unknown properties are rejected and errors are reported per field.

use rust_decimal::Decimal;
use serde_json::{Map, Value};
use std::str::FromStr;

use crate::error::{AppError, AppResult, FieldError};

pub enum Rule {
    NotEmpty,
    MinLen(usize),
    MaxLen(usize),
    Email,
    Jwt,
    StrongPassword,
    KenyanMobile,
}

pub struct Fields {
    obj: Map<String, Value>,
    errors: Vec<FieldError>,
}

/// JS string length is counted in UTF-16 code units; keep that behaviour.
fn js_len(s: &str) -> usize {
    s.encode_utf16().count()
}

impl Fields {
    pub fn parse(value: Value, allowed: &[&str]) -> AppResult<Self> {
        let Value::Object(obj) = value else {
            return Err(AppError::bad_request("request body must be a JSON object"));
        };
        let mut errors = Vec::new();
        for key in obj.keys().filter(|k| !allowed.contains(&k.as_str())) {
            errors.push(FieldError {
                field: key.clone(),
                messages: vec![format!("property {key} should not exist")],
            });
        }
        Ok(Fields { obj, errors })
    }

    fn fail(&mut self, field: &str, message: impl Into<String>) {
        let message = message.into();
        match self.errors.iter_mut().find(|e| e.field == field) {
            Some(e) => e.messages.push(message),
            None => self.errors.push(FieldError {
                field: field.to_string(),
                messages: vec![message],
            }),
        }
    }

    pub fn finish(self) -> AppResult<()> {
        if self.errors.is_empty() {
            Ok(())
        } else {
            Err(AppError::Validation(self.errors))
        }
    }

    fn present(&self, field: &str) -> Option<&Value> {
        self.obj.get(field).filter(|v| !v.is_null())
    }

    /// `@IsOptional() @IsString()`
    pub fn optional_string(&mut self, field: &str, rules: &[Rule]) -> Option<String> {
        self.present(field)?;
        Some(self.string(field, rules))
    }

    /// `@IsString()` plus the given rules. Returns an empty string on failure;
    /// callers must call [`Fields::finish`] before using the result.
    pub fn string(&mut self, field: &str, rules: &[Rule]) -> String {
        let value = match self.present(field) {
            Some(Value::String(s)) => s.clone(),
            _ => {
                if rules.iter().any(|r| matches!(r, Rule::NotEmpty)) && self.present(field).is_none() {
                    self.fail(field, format!("{field} should not be empty"));
                }
                if rules.iter().any(|r| matches!(r, Rule::Email)) {
                    self.fail(field, format!("{field} must be an email"));
                } else if rules.iter().any(|r| matches!(r, Rule::Jwt)) {
                    self.fail(field, format!("{field} must be a jwt string"));
                }
                self.fail(field, format!("{field} must be a string"));
                return String::new();
            }
        };
        for rule in rules {
            match rule {
                Rule::NotEmpty if value.is_empty() => self.fail(field, format!("{field} should not be empty")),
                Rule::MinLen(n) if js_len(&value) < *n => {
                    self.fail(field, format!("{field} must be longer than or equal to {n} characters"))
                }
                Rule::MaxLen(n) if js_len(&value) > *n => {
                    self.fail(field, format!("{field} must be shorter than or equal to {n} characters"))
                }
                Rule::Email if !is_email(&value) => self.fail(field, format!("{field} must be an email")),
                Rule::Jwt if !is_jwt(&value) => self.fail(field, format!("{field} must be a jwt string")),
                Rule::StrongPassword if !is_strong_password(&value) => self.fail(
                    field,
                    "password must be at least 8 characters and include uppercase, lowercase, and a digit or special character.",
                ),
                Rule::KenyanMobile if !is_kenyan_mobile_input(&value) => {
                    self.fail(field, format!("{field} must match /^(?:254|0|\\+254)[17]\\d{{8}}$/ regular expression"))
                }
                _ => {}
            }
        }
        value
    }

    /// `@IsNotEmpty()` only: the original did not require this field to be a
    /// string (withdrawals), but a non-string can never match a stored hash.
    pub fn non_empty_any(&mut self, field: &str) -> String {
        match self.present(field) {
            Some(Value::String(s)) if !s.is_empty() => s.clone(),
            Some(Value::String(_)) | None => {
                self.fail(field, format!("{field} should not be empty"));
                String::new()
            }
            Some(other) => other.to_string(),
        }
    }

    /// `@IsInt() @Min(min) @Max(max)`
    pub fn int(&mut self, field: &str, min: i64, max: i64) -> i64 {
        let n = match self.present(field) {
            Some(Value::Number(n)) => n.as_i64().or_else(|| {
                n.as_f64()
                    .filter(|f| f.fract() == 0.0 && f.abs() < 9.0e15)
                    .map(|f| f as i64)
            }),
            _ => None,
        };
        let Some(n) = n else {
            self.fail(field, format!("{field} must be an integer number"));
            return 0;
        };
        if n < min {
            self.fail(field, format!("{field} must not be less than {min}"));
        }
        if n > max {
            self.fail(field, format!("{field} must not be greater than {max}"));
        }
        n
    }

    /// `@IsNumber({ maxDecimalPlaces: 2 }) @Min(0.01)`, parsed exactly (no floats).
    pub fn money(&mut self, field: &str) -> Decimal {
        let parsed = match self.present(field) {
            Some(Value::Number(n)) => parse_decimal(&n.to_string()),
            _ => None,
        };
        let Some(d) = parsed else {
            self.fail(
                field,
                format!("{field} must be a number conforming to the specified constraints"),
            );
            return Decimal::ZERO;
        };
        if d.normalize().scale() > 2 {
            self.fail(
                field,
                format!("{field} must be a number conforming to the specified constraints"),
            );
        } else if d < Decimal::new(1, 2) {
            self.fail(field, format!("{field} must not be less than 0.01"));
        } else if d > MAX_AMOUNT {
            self.fail(field, format!("{field} must not be greater than 1000000000000"));
        }
        d
    }
}

/// Far below the NUMERIC(18,2) ceiling, so balances can never overflow the column.
pub const MAX_AMOUNT: Decimal = Decimal::from_parts(3_567_587_328, 232, 0, false, 0); // 1e12 (see test)

fn parse_decimal(text: &str) -> Option<Decimal> {
    Decimal::from_str(text)
        .ok()
        .or_else(|| Decimal::from_scientific(text).ok())
}

pub fn is_jwt(s: &str) -> bool {
    let parts: Vec<&str> = s.split('.').collect();
    parts.len() == 3
        && parts.iter().all(|p| {
            !p.is_empty()
                && p.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b'=')
        })
}

/// Pragmatic RFC-5322 subset (what `validator.js` accepts in practice).
pub fn is_email(s: &str) -> bool {
    if s.len() > 100 || s.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return false;
    }
    let Some((local, domain)) = s.rsplit_once('@') else {
        return false;
    };
    if local.is_empty() || local.len() > 64 || local.starts_with('.') || local.ends_with('.') || local.contains("..") {
        return false;
    }
    let local_ok = local
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b".!#$%&'*+/=?^_`{|}~-".contains(&b));
    if !local_ok {
        return false;
    }
    let labels: Vec<&str> = domain.split('.').collect();
    if labels.len() < 2 {
        return false;
    }
    let tld = labels[labels.len() - 1];
    labels.iter().all(|l| {
        !l.is_empty()
            && l.len() <= 63
            && !l.starts_with('-')
            && !l.ends_with('-')
            && l.chars().all(|c| c.is_alphanumeric() || c == '-')
    }) && tld.chars().count() >= 2
        && tld.chars().all(|c| c.is_alphabetic())
}

/// `/^(?=.*[A-Z])(?=.*[a-z])(?=.*(?:\d|\W)).{8,}$/` — `.` never matches line
/// terminators, so a password containing one cannot match.
pub fn is_strong_password(s: &str) -> bool {
    if js_len(s) < 8 || s.chars().any(|c| matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}')) {
        return false;
    }
    let upper = s.chars().any(|c| c.is_ascii_uppercase());
    let lower = s.chars().any(|c| c.is_ascii_lowercase());
    let digit_or_special = s
        .chars()
        .any(|c| c.is_ascii_digit() || !(c.is_ascii_alphanumeric() || c == '_'));
    upper && lower && digit_or_special
}

/// `/^(?:254|0|\+254)[17]\d{8}$/`
pub fn is_kenyan_mobile_input(s: &str) -> bool {
    let rest = s
        .strip_prefix("+254")
        .or_else(|| s.strip_prefix("254"))
        .or_else(|| s.strip_prefix('0'));
    match rest {
        Some(r) => {
            let b = r.as_bytes();
            b.len() == 9 && (b[0] == b'1' || b[0] == b'7') && b[1..].iter().all(u8::is_ascii_digit)
        }
        None => false,
    }
}

// ---------------------------------------------------------------- DTOs

pub struct RegisterDto {
    pub first_name: Option<String>,
    pub last_name: Option<String>,
    pub email: String,
    pub password: String,
}

impl RegisterDto {
    pub fn parse(body: Value) -> AppResult<Self> {
        let mut f = Fields::parse(body, &["firstName", "lastName", "email", "password"])?;
        let first_name = f.optional_string("firstName", &[Rule::MaxLen(100)]);
        let last_name = f.optional_string("lastName", &[Rule::MaxLen(100)]);
        let email = f.string("email", &[Rule::NotEmpty, Rule::Email]);
        let password = f.string("password", &[Rule::NotEmpty, Rule::MinLen(8), Rule::StrongPassword]);
        f.finish()?;
        Ok(Self {
            first_name,
            last_name,
            email,
            password,
        })
    }
}

pub struct LoginDto {
    pub email: String,
    pub password: String,
}

impl LoginDto {
    pub fn parse(body: Value) -> AppResult<Self> {
        let mut f = Fields::parse(body, &["email", "password"])?;
        let email = f.string("email", &[Rule::NotEmpty, Rule::Email]);
        let password = f.string("password", &[Rule::NotEmpty]);
        f.finish()?;
        Ok(Self { email, password })
    }
}

pub struct RefreshTokenDto {
    pub token: String,
}

impl RefreshTokenDto {
    pub fn parse(body: Value) -> AppResult<Self> {
        let mut f = Fields::parse(body, &["token"])?;
        let token = f.string("token", &[Rule::NotEmpty, Rule::Jwt]);
        f.finish()?;
        Ok(Self { token })
    }
}

pub struct PassphraseDto {
    pub passphrase: String,
}

impl PassphraseDto {
    /// Used for both wallet creation and passphrase change.
    pub fn parse(body: Value) -> AppResult<Self> {
        let mut f = Fields::parse(body, &["passphrase"])?;
        let passphrase = f.string("passphrase", &[Rule::NotEmpty, Rule::MinLen(8)]);
        f.finish()?;
        Ok(Self { passphrase })
    }
}

pub struct DepositDto {
    pub amount: Decimal,
}

impl DepositDto {
    pub fn parse(body: Value) -> AppResult<Self> {
        let mut f = Fields::parse(body, &["amount"])?;
        let amount = f.money("amount");
        f.finish()?;
        Ok(Self { amount })
    }
}

pub struct WithdrawDto {
    pub amount: Decimal,
    pub passphrase: String,
}

impl WithdrawDto {
    pub fn parse(body: Value) -> AppResult<Self> {
        let mut f = Fields::parse(body, &["amount", "passphrase"])?;
        let amount = f.money("amount");
        let passphrase = f.non_empty_any("passphrase");
        f.finish()?;
        Ok(Self { amount, passphrase })
    }
}

pub struct TransferDto {
    pub recipient_address: String,
    pub amount: Decimal,
    pub passphrase: String,
}

impl TransferDto {
    pub fn parse(body: Value) -> AppResult<Self> {
        let mut f = Fields::parse(body, &["recipientAddress", "amount", "passphrase"])?;
        let recipient_address = f.string("recipientAddress", &[Rule::NotEmpty]);
        let amount = f.money("amount");
        let passphrase = f.string("passphrase", &[Rule::NotEmpty]);
        f.finish()?;
        Ok(Self {
            recipient_address,
            amount,
            passphrase,
        })
    }
}

pub struct StkPushDto {
    pub phone_number: String,
    pub amount: i64,
}

impl StkPushDto {
    pub fn parse(body: Value) -> AppResult<Self> {
        let mut f = Fields::parse(body, &["phoneNumber", "amount"])?;
        let phone_number = f.string("phoneNumber", &[Rule::KenyanMobile]);
        let amount = f.int("amount", 1, 250_000);
        f.finish()?;
        Ok(Self { phone_number, amount })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn messages(err: AppError) -> Vec<(String, Vec<String>)> {
        match err {
            AppError::Validation(v) => v.into_iter().map(|e| (e.field, e.messages)).collect(),
            other => panic!("expected validation error, got {other:?}"),
        }
    }

    #[test]
    fn max_amount_constant_is_one_trillion() {
        assert_eq!(MAX_AMOUNT, Decimal::from(1_000_000_000_000i64));
    }

    #[test]
    fn rejects_unknown_properties() {
        let err = LoginDto::parse(json!({ "email": "a@b.co", "password": "x", "admin": true }))
            .err()
            .unwrap();
        assert_eq!(
            messages(err),
            vec![("admin".to_string(), vec!["property admin should not exist".to_string()])]
        );
    }

    #[test]
    fn rejects_non_object_bodies() {
        assert!(matches!(LoginDto::parse(json!([1, 2])), Err(AppError::Http(_, m)) if m.contains("JSON object")));
    }

    #[test]
    fn register_rules() {
        assert!(RegisterDto::parse(json!({ "email": "ada@example.com", "password": "Passw0rd!" })).is_ok());
        for bad in [
            "short1A",
            "alllowercase1",
            "ALLUPPERCASE1",
            "NoDigitsOrSpecial",
            "Has\nNewline1A",
        ] {
            assert!(
                RegisterDto::parse(json!({ "email": "ada@example.com", "password": bad })).is_err(),
                "{bad}"
            );
        }
        assert!(RegisterDto::parse(json!({ "email": "not-an-email", "password": "Passw0rd!" })).is_err());
        assert!(
            RegisterDto::parse(json!({ "email": "ada@example.com", "password": "Passw0rd!", "firstName": 5 })).is_err()
        );
        assert!(
            RegisterDto::parse(json!({ "email": "ada@example.com", "password": "Passw0rd!", "firstName": null }))
                .is_ok()
        );
    }

    #[test]
    fn stk_push_rules() {
        assert!(StkPushDto::parse(json!({ "phoneNumber": "0712345678", "amount": 100 })).is_ok());
        assert!(StkPushDto::parse(json!({ "phoneNumber": "+254112345678", "amount": 250000 })).is_ok());
        for amount in [json!(0), json!(-1), json!(250001), json!(10.5), json!("100")] {
            assert!(StkPushDto::parse(json!({ "phoneNumber": "0712345678", "amount": amount })).is_err());
        }
        for phone in ["0612345678", "254612345678", "07123456", "٠٧١٢٣٤٥٦٧٨"] {
            assert!(
                StkPushDto::parse(json!({ "phoneNumber": phone, "amount": 100 })).is_err(),
                "{phone}"
            );
        }
    }

    #[test]
    fn money_is_exact_and_limited_to_two_places() {
        let ok = |v: Value| DepositDto::parse(json!({ "amount": v })).map(|d| d.amount);
        assert_eq!(ok(json!(10)).unwrap(), Decimal::from(10));
        assert_eq!(ok(json!(10.5)).unwrap(), Decimal::new(105, 1));
        assert_eq!(ok(json!(0.01)).unwrap(), Decimal::new(1, 2));
        assert_eq!(ok(json!(1e2)).unwrap(), Decimal::from(100));
        assert!(ok(json!(0.001)).is_err());
        assert!(ok(json!(0)).is_err());
        assert!(ok(json!(-5)).is_err());
        assert!(ok(json!("5")).is_err());
        assert!(ok(json!(1e15)).is_err());
    }

    #[test]
    fn jwt_shape() {
        assert!(is_jwt("aaa.bbb.ccc"));
        assert!(!is_jwt("aaa.bbb"));
        assert!(!is_jwt("aaa..ccc"));
    }
}
