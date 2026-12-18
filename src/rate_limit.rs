//! In-memory fixed-window rate limiting per client IP, equivalent to
//! `express-rate-limit`'s default memory store (single instance only).

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::extract::{ConnectInfo, Request, State};
use axum::http::{header, HeaderValue, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::json;

pub struct RateLimiter {
    limit: u32,
    window: Duration,
    message: &'static str,
    trust_proxy: bool,
    hits: Mutex<HashMap<IpAddr, (Instant, u32)>>,
}

impl RateLimiter {
    pub fn new(limit: u32, window: Duration, message: &'static str, trust_proxy: bool) -> Arc<Self> {
        Arc::new(Self {
            limit,
            window,
            message,
            trust_proxy,
            hits: Mutex::new(HashMap::new()),
        })
    }

    /// Returns `(allowed, remaining, seconds_until_reset)`.
    fn hit(&self, ip: IpAddr, now: Instant) -> (bool, u32, u64) {
        let mut hits = self.hits.lock().unwrap_or_else(|e| e.into_inner());
        if hits.len() > 10_000 {
            hits.retain(|_, (start, _)| now.duration_since(*start) < self.window);
        }
        let entry = hits.entry(ip).or_insert((now, 0));
        if now.duration_since(entry.0) >= self.window {
            *entry = (now, 0);
        }
        entry.1 = entry.1.saturating_add(1);
        let reset = self.window.saturating_sub(now.duration_since(entry.0)).as_secs().max(1);
        (entry.1 <= self.limit, self.limit.saturating_sub(entry.1), reset)
    }

    fn client_ip(&self, req: &Request) -> IpAddr {
        if self.trust_proxy {
            let forwarded = req
                .headers()
                .get("x-forwarded-for")
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.rsplit(',').next())
                .and_then(|v| v.trim().parse::<IpAddr>().ok());
            if let Some(ip) = forwarded {
                return ip;
            }
        }
        req.extensions()
            .get::<ConnectInfo<SocketAddr>>()
            .map(|c| c.0.ip())
            .unwrap_or(IpAddr::from([0, 0, 0, 0]))
    }
}

pub async fn limit(State(limiter): State<Arc<RateLimiter>>, req: Request, next: Next) -> Response {
    let ip = limiter.client_ip(&req);
    let (allowed, remaining, reset) = limiter.hit(ip, Instant::now());
    let mut res = if allowed {
        next.run(req).await
    } else {
        let mut r = (
            StatusCode::TOO_MANY_REQUESTS,
            Json(json!({ "message": limiter.message })),
        )
            .into_response();
        if let Ok(v) = HeaderValue::from_str(&reset.to_string()) {
            r.headers_mut().insert(header::RETRY_AFTER, v);
        }
        r
    };
    let h = res.headers_mut();
    if let Ok(v) = HeaderValue::from_str(&format!(
        "limit={}, remaining={}, reset={}",
        limiter.limit, remaining, reset
    )) {
        h.insert("ratelimit", v);
    }
    if let Ok(v) = HeaderValue::from_str(&format!("{};w={}", limiter.limit, limiter.window.as_secs())) {
        h.insert("ratelimit-policy", v);
    }
    res
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_after_limit_and_resets_after_window() {
        let rl = RateLimiter::new(2, Duration::from_secs(10), "slow down", false);
        let ip: IpAddr = "10.0.0.1".parse().unwrap();
        let t0 = Instant::now();
        assert!(rl.hit(ip, t0).0);
        assert!(rl.hit(ip, t0).0);
        assert!(!rl.hit(ip, t0).0);
        assert!(rl.hit("10.0.0.2".parse().unwrap(), t0).0);
        assert!(rl.hit(ip, t0 + Duration::from_secs(11)).0);
    }
}
