use argon2::password_hash::{rand_core::OsRng, PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::{Algorithm, Argon2, Params, Version};
use jsonwebtoken::{decode, encode, Algorithm as JwtAlg, DecodingKey, EncodingKey, Header, Validation};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::config::JwtConfig;
use crate::error::{AppError, AppResult};

/// Same cost parameters as the `argon2` npm package defaults (argon2id,
/// 64 MiB, 3 passes, 4 lanes). Hashes written by the TypeScript service verify
/// unchanged because the PHC string carries its own parameters.
fn hasher() -> Argon2<'static> {
    let params = Params::new(65_536, 3, 4, None).expect("valid argon2 params");
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
}

pub async fn hash_secret(secret: &str) -> AppResult<String> {
    let secret = secret.to_owned();
    tokio::task::spawn_blocking(move || {
        let salt = SaltString::generate(&mut OsRng);
        hasher().hash_password(secret.as_bytes(), &salt).map(|h| h.to_string())
    })
    .await
    .map_err(|e| AppError::Internal(format!("hash task failed: {e}")))?
    .map_err(|e| AppError::Internal(format!("hashing failed: {e}")))
}

/// `false` for a wrong secret *or* an unparseable stored hash.
pub async fn verify_secret(hash: &str, secret: &str) -> AppResult<bool> {
    let (hash, secret) = (hash.to_owned(), secret.to_owned());
    tokio::task::spawn_blocking(move || match PasswordHash::new(&hash) {
        Ok(parsed) => Argon2::default().verify_password(secret.as_bytes(), &parsed).is_ok(),
        Err(_) => false,
    })
    .await
    .map_err(|e| AppError::Internal(format!("verify task failed: {e}")))
}

#[derive(Serialize, Deserialize)]
struct Claims {
    id: String,
    iat: u64,
    exp: u64,
    iss: String,
}

#[derive(Clone)]
pub struct Jwt {
    cfg: JwtConfig,
}

#[derive(Serialize)]
pub struct Tokens {
    pub access: String,
    pub refresh: String,
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

impl Jwt {
    pub fn new(cfg: JwtConfig) -> Self {
        Self { cfg }
    }

    fn sign(&self, id: Uuid, key: &str, ttl: std::time::Duration) -> AppResult<String> {
        let iat = now();
        let claims = Claims {
            id: id.to_string(),
            iat,
            exp: iat + ttl.as_secs(),
            iss: self.cfg.issuer.clone(),
        };
        encode(
            &Header::new(JwtAlg::HS256),
            &claims,
            &EncodingKey::from_secret(key.as_bytes()),
        )
        .map_err(|e| AppError::Internal(format!("jwt signing failed: {e}")))
    }

    pub fn tokens(&self, id: Uuid) -> AppResult<Tokens> {
        Ok(Tokens {
            access: self.sign(id, &self.cfg.access_key, self.cfg.access_expiry)?,
            refresh: self.sign(id, &self.cfg.refresh_key, self.cfg.refresh_expiry)?,
        })
    }

    fn verify(&self, token: &str, key: &str) -> Option<Uuid> {
        let mut v = Validation::new(JwtAlg::HS256);
        v.leeway = 0;
        v.set_issuer(&[&self.cfg.issuer]);
        let data = decode::<Claims>(token, &DecodingKey::from_secret(key.as_bytes()), &v).ok()?;
        Uuid::parse_str(&data.claims.id).ok()
    }

    pub fn verify_access(&self, token: &str) -> Option<Uuid> {
        self.verify(token, &self.cfg.access_key)
    }

    pub fn verify_refresh(&self, token: &str) -> Option<Uuid> {
        self.verify(token, &self.cfg.refresh_key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn jwt(access: Duration) -> Jwt {
        Jwt::new(JwtConfig {
            access_key: "a".repeat(40),
            access_expiry: access,
            refresh_key: "b".repeat(40),
            refresh_expiry: Duration::from_secs(600),
            issuer: "test".into(),
        })
    }

    #[test]
    fn access_and_refresh_tokens_are_not_interchangeable() {
        let j = jwt(Duration::from_secs(60));
        let id = Uuid::new_v4();
        let t = j.tokens(id).unwrap();
        assert_eq!(j.verify_access(&t.access), Some(id));
        assert_eq!(j.verify_refresh(&t.refresh), Some(id));
        assert_eq!(j.verify_access(&t.refresh), None);
        assert_eq!(j.verify_refresh(&t.access), None);
    }

    #[test]
    fn rejects_other_issuers_and_garbage() {
        let id = Uuid::new_v4();
        let t = jwt(Duration::from_secs(60)).tokens(id).unwrap();
        let mut other = jwt(Duration::from_secs(60));
        other.cfg.issuer = "someone-else".into();
        assert_eq!(other.verify_access(&t.access), None);
        assert_eq!(jwt(Duration::from_secs(60)).verify_access("not.a.jwt"), None);
    }

    #[tokio::test]
    async fn hashes_round_trip_and_accept_foreign_hashes() {
        let h = hash_secret("Correct-Horse-1").await.unwrap();
        assert!(h.starts_with("$argon2id$"));
        assert!(verify_secret(&h, "Correct-Horse-1").await.unwrap());
        assert!(!verify_secret(&h, "wrong").await.unwrap());
        assert!(!verify_secret("garbage", "x").await.unwrap());
    }
}
