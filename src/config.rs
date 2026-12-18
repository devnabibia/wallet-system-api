use std::time::Duration;

#[derive(Clone, Debug)]
pub struct MpesaConfig {
    pub base_url: String,
    pub consumer_key: String,
    pub consumer_secret: String,
    pub shortcode: String,
    pub passkey: String,
    pub callback_url: String,
    pub callback_token: String,
}

#[derive(Clone, Debug)]
pub struct JwtConfig {
    pub access_key: String,
    pub access_expiry: Duration,
    pub refresh_key: String,
    pub refresh_expiry: Duration,
    pub issuer: String,
}

#[derive(Clone, Debug)]
pub struct Config {
    pub port: u16,
    pub production: bool,
    pub database_url: String,
    pub jwt: JwtConfig,
    pub allow_manual_deposits: bool,
    /// `None` when the M-Pesa variables are missing; endpoints then answer 503.
    pub mpesa: Option<MpesaConfig>,
    pub mpesa_reconcile_batch_size: i64,
    /// Read the client IP from the right-most `X-Forwarded-For` entry.
    pub trust_proxy: bool,
    pub run_migrations: bool,
}

fn env(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.is_empty())
}

fn flag(name: &str, default: bool) -> bool {
    env(name).map(|v| v == "true").unwrap_or(default)
}

/// Parses durations the way the original `jsonwebtoken` options were written:
/// `"10m"`, `"7d"`, `"1h"`, `"30s"`, `"2w"`; a bare number means seconds.
pub fn parse_duration(input: &str) -> Result<Duration, String> {
    let s = input.trim();
    let split = s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len());
    let (digits, unit) = s.split_at(split);
    let n: u64 = digits.parse().map_err(|_| format!("invalid duration \"{input}\""))?;
    let mult = match unit.trim() {
        "" | "s" => 1,
        "m" => 60,
        "h" => 3_600,
        "d" => 86_400,
        "w" => 604_800,
        _ => return Err(format!("invalid duration \"{input}\"")),
    };
    if n == 0 {
        return Err(format!("duration \"{input}\" must be positive"));
    }
    Ok(Duration::from_secs(n * mult))
}

impl Config {
    pub fn from_env() -> Result<Self, String> {
        let database_url = env("DATABASE_URL").ok_or("DATABASE_URL is required")?;
        let access_key = env("JWT_ACCESS_KEY").ok_or("JWT_ACCESS_KEY is required")?;
        let refresh_key = env("JWT_REFRESH_KEY").ok_or("JWT_REFRESH_KEY is required")?;
        if access_key == refresh_key {
            return Err("JWT_ACCESS_KEY and JWT_REFRESH_KEY must be different secrets".into());
        }
        let jwt = JwtConfig {
            access_key,
            access_expiry: parse_duration(&env("JWT_ACCESS_EXPIRY").ok_or("JWT_ACCESS_EXPIRY is required")?)?,
            refresh_key,
            refresh_expiry: parse_duration(&env("JWT_REFRESH_EXPIRY").ok_or("JWT_REFRESH_EXPIRY is required")?)?,
            issuer: env("JWT_ISSUER").ok_or("JWT_ISSUER is required")?,
        };

        let mpesa = match (
            env("MPESA_CONSUMER_KEY"),
            env("MPESA_CONSUMER_SECRET"),
            env("MPESA_SHORTCODE"),
            env("MPESA_PASSKEY"),
            env("MPESA_CALLBACK_URL"),
            env("MPESA_CALLBACK_TOKEN"),
        ) {
            (
                Some(consumer_key),
                Some(consumer_secret),
                Some(shortcode),
                Some(passkey),
                Some(callback_url),
                Some(callback_token),
            ) => {
                let production = env("MPESA_ENVIRONMENT").as_deref() == Some("production");
                Some(MpesaConfig {
                    base_url: if production {
                        "https://api.safaricom.co.ke"
                    } else {
                        "https://sandbox.safaricom.co.ke"
                    }
                    .to_string(),
                    consumer_key,
                    consumer_secret,
                    shortcode,
                    passkey,
                    callback_url,
                    callback_token,
                })
            }
            _ => None,
        };

        Ok(Config {
            port: env("PORT")
                .map(|p| p.parse().map_err(|_| "PORT must be a number".to_string()))
                .transpose()?
                .unwrap_or(3000),
            production: env("NODE_ENV").as_deref() == Some("production"),
            database_url,
            jwt,
            allow_manual_deposits: flag("ALLOW_MANUAL_DEPOSITS", false),
            mpesa,
            mpesa_reconcile_batch_size: env("MPESA_RECONCILE_BATCH_SIZE")
                .and_then(|v| v.parse().ok())
                .unwrap_or(100),
            trust_proxy: flag("TRUST_PROXY", false),
            run_migrations: flag("RUN_MIGRATIONS", true),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_durations() {
        assert_eq!(parse_duration("10m").unwrap(), Duration::from_secs(600));
        assert_eq!(parse_duration("7d").unwrap(), Duration::from_secs(604_800));
        assert_eq!(parse_duration("45").unwrap(), Duration::from_secs(45));
        assert!(parse_duration("soon").is_err());
        assert!(parse_duration("0m").is_err());
    }
}
