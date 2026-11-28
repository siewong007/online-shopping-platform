use std::{
    collections::HashMap,
    net::{IpAddr, SocketAddr},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use axum::{
    Json,
    extract::{ConnectInfo, Request, State},
    http::{HeaderMap, StatusCode},
    middleware::Next,
    response::{IntoResponse, Response},
};

use crate::{app_state::AppState, client_ip};

const WINDOW: Duration = Duration::from_secs(60);
const SWEEP_INTERVAL: Duration = Duration::from_secs(10);
const DEFAULT_REQUESTS_PER_MINUTE: u32 = 120;
const SWEEP_THRESHOLD: usize = 4096;
const MAX_TRACKED_KEYS: usize = 16_384;

/// Dependency-free fixed-window rate limiter for the public routes, keyed on the trusted
/// client IP (IPv6 normalized to `/64` to prevent host-bit rotation). Disabled unless a positive
/// `RATE_LIMIT_PER_MINUTE` is configured.
#[derive(Clone)]
pub struct RateLimiter {
    pub requests_per_minute: u32,
    state: Arc<Mutex<RateLimiterState>>,
}

struct RateLimiterState {
    windows: HashMap<IpAddr, Window>,
    last_sweep: Instant,
}

struct Window {
    count: u32,
    started_at: Instant,
}

impl RateLimiter {
    pub fn disabled() -> Self {
        Self::new(0)
    }

    pub fn new(requests_per_minute: u32) -> Self {
        Self {
            requests_per_minute,
            state: Arc::new(Mutex::new(RateLimiterState {
                windows: HashMap::new(),
                last_sweep: Instant::now(),
            })),
        }
    }

    pub fn from_environment() -> Self {
        let requests_per_minute = match std::env::var("RATE_LIMIT_PER_MINUTE") {
            Ok(raw) => raw.trim().parse().unwrap_or(DEFAULT_REQUESTS_PER_MINUTE),
            Err(_) => DEFAULT_REQUESTS_PER_MINUTE,
        };
        Self::new(requests_per_minute)
    }

    /// Returns whether this request is within the current 60-second window for `ip`.
    fn allows(&self, ip: IpAddr) -> bool {
        if self.requests_per_minute == 0 {
            return true;
        }
        let key = client_ip::normalize_ip_for_rate_limit(ip);
        let now = Instant::now();
        let mut guard = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);

        if guard.windows.len() > SWEEP_THRESHOLD
            && now.duration_since(guard.last_sweep) >= SWEEP_INTERVAL
        {
            guard
                .windows
                .retain(|_, window| now.duration_since(window.started_at) < WINDOW);
            guard.last_sweep = now;
            if guard.windows.len() < SWEEP_THRESHOLD / 2 {
                guard.windows.shrink_to(SWEEP_THRESHOLD);
            }
        }

        if !guard.windows.contains_key(&key) && guard.windows.len() >= MAX_TRACKED_KEYS {
            if now.duration_since(guard.last_sweep) >= Duration::from_secs(1) {
                guard
                    .windows
                    .retain(|_, window| now.duration_since(window.started_at) < WINDOW);
                guard.last_sweep = now;
            }
            if guard.windows.len() >= MAX_TRACKED_KEYS {
                // Bounded eviction: never lock out legitimate new shoppers when a distributed flood
                // fills the map; evict the oldest window entry instead.
                if let Some(oldest_key) = guard
                    .windows
                    .iter()
                    .min_by_key(|(_, window)| window.started_at)
                    .map(|(entry_key, _)| *entry_key)
                {
                    guard.windows.remove(&oldest_key);
                }
            }
        }

        let window = guard.windows.entry(key).or_insert_with(|| Window {
            count: 0,
            started_at: now,
        });
        if now.duration_since(window.started_at) >= WINDOW {
            *window = Window {
                count: 0,
                started_at: now,
            };
        }
        window.count += 1;
        window.count <= self.requests_per_minute
    }
}

/// Axum middleware mounting the limiter. Applied only to the unauthenticated public surfaces
/// (`/api/storefront*`, `/api/checkout*`, `/api/customer-portal/lookup`, `/api/account/*`,
/// `/api/support*`) — never to `/api/health`.
pub async fn limit(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    request: Request,
    next: Next,
) -> Response {
    // `parse_client_ip_with_options` always yields a validated address; fall back to normalized peer regardless.
    let ip = client_ip::parse_client_ip_with_options(
        &headers,
        peer,
        state.trust_proxy,
        state.trust_cloudflare_header,
    );
    if !state.rate_limiter.allows(ip) {
        return (
            StatusCode::TOO_MANY_REQUESTS,
            [("Retry-After", "60")],
            Json(serde_json::json!({ "error": "Too many requests" })),
        )
            .into_response();
    }
    next.run(request).await
}
