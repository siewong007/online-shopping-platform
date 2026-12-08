use std::{env, io::ErrorKind, net::SocketAddr, time::Duration};

use anyhow::Context;
use online_shopping_api::{
    app_state::AppState,
    db,
    modules::{auth, payments::activation::PaymentActivationMode},
    routes,
};
use sqlx::postgres::PgPoolOptions;
use tokio::net::TcpListener;
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    dotenvy::dotenv().ok();

    tracing_subscriber::registry()
        .with(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info,tower_http=info")),
        )
        .with(tracing_subscriber::fmt::layer())
        .init();

    let database_url = env::var("DATABASE_URL").context("DATABASE_URL must be set")?;
    let app_host = env::var("APP_HOST").unwrap_or_else(|_| "127.0.0.1".to_string());
    let app_port = env::var("APP_PORT").unwrap_or_else(|_| "4000".to_string());
    let frontend_origin_raw = env::var("FRONTEND_ORIGIN")
        .unwrap_or_else(|_| "http://localhost:5173".to_string())
        .trim()
        .trim_end_matches('/')
        .to_string();
    let frontend_origin = frontend_origin_raw.parse()?;
    // Resolved once, before the listener exists: a typo in the setting stops the process instead
    // of becoming a runtime rejection nobody investigates. An unset setting is `disabled`.
    let payment_activation_mode = PaymentActivationMode::from_environment()
        .context("PAYMENT_ACTIVATION_MODE must be `disabled`, `controlled` or `public`")?;
    let emailer = online_shopping_api::emailer::Emailer::from_environment()
        .context("transactional email configuration is invalid")?;
    let mfa = online_shopping_api::modules::mfa::service::MfaConfig::from_environment()
        .context("MFA_ENCRYPTION_KEY is invalid")?;
    let trust_proxy = online_shopping_api::client_ip::trust_proxy_from_environment();
    let trust_cloudflare_header =
        online_shopping_api::client_ip::trust_cloudflare_header_from_environment();
    let rate_limiter = online_shopping_api::rate_limit::RateLimiter::from_environment();
    // APP_ENV gates production-only runtime checks and disables dev-only compatibility paths.
    let app_is_production = env::var("APP_ENV")
        .map(|value| value.trim().eq_ignore_ascii_case("production"))
        .unwrap_or(false);
    let allow_legacy_unpaid_checkout = env::var("ALLOW_LEGACY_UNPAID_CHECKOUT")
        .map(|value| matches!(value.trim().to_ascii_lowercase().as_str(), "true" | "1"))
        .unwrap_or(false);
    let public_storefront_enabled = env::var("PUBLIC_STOREFRONT_ENABLED")
        .map(|value| matches!(value.trim().to_ascii_lowercase().as_str(), "true" | "1"))
        .unwrap_or(false);
    let public_prices_enabled = env::var("PUBLIC_PRICES_ENABLED")
        .map(|value| matches!(value.trim().to_ascii_lowercase().as_str(), "true" | "1"))
        .unwrap_or(false);
    let public_product_images_enabled = env::var("PUBLIC_PRODUCT_IMAGES_ENABLED")
        .map(|value| matches!(value.trim().to_ascii_lowercase().as_str(), "true" | "1"))
        .unwrap_or(false);
    let hitpay_is_production = env::var("HITPAY_MODE")
        .map(|value| value.trim().eq_ignore_ascii_case("production"))
        .unwrap_or(false);
    let senangpay_is_live = env::var("SENANGPAY_MODE")
        .map(|value| value.trim().eq_ignore_ascii_case("live"))
        .unwrap_or(false);
    if allow_legacy_unpaid_checkout
        && (app_is_production || hitpay_is_production || senangpay_is_live)
    {
        anyhow::bail!(
            "ALLOW_LEGACY_UNPAID_CHECKOUT=true cannot be enabled alongside APP_ENV=production, HITPAY_MODE=production, or SENANGPAY_MODE=live"
        );
    }

    let expected_turnstile_hostname = if app_is_production {
        reqwest::Url::parse(&frontend_origin_raw)
            .ok()
            .and_then(|url| url.host_str().map(str::to_string))
            .filter(|host| !matches!(host.as_str(), "localhost" | "127.0.0.1"))
    } else {
        None
    };
    let turnstile =
        online_shopping_api::turnstile::TurnstileConfig::from_environment_with_production(
            app_is_production,
        )
        .with_expected_hostname(expected_turnstile_hostname);

    let max_db_connections: u32 = env::var("DATABASE_MAX_CONNECTIONS")
        .ok()
        .and_then(|value| value.trim().parse::<u32>().ok())
        .map(|value| value.clamp(5, 100))
        .unwrap_or(25);
    let pool = PgPoolOptions::new()
        .max_connections(max_db_connections)
        .min_connections(2)
        .acquire_timeout(Duration::from_secs(10))
        .idle_timeout(Duration::from_secs(300))
        .max_lifetime(Duration::from_secs(1800))
        .connect(&database_url)
        .await
        .context("failed to connect to PostgreSQL")?;

    auth::service::ensure_seed_admin(&pool)
        .await
        .context("failed to ensure seed admin user")?;

    let _ = tokio::task::spawn_blocking(online_shopping_api::security::prewarm_dummy_password_hash)
        .await;

    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    let sweep_handle = spawn_abandoned_stock_sweep(pool.clone(), shutdown_rx.clone());
    let outbox_handle = emailer.spawn_outbox_worker(pool.clone(), shutdown_rx);

    tracing::info!(
        mode = payment_activation_mode.as_str(),
        "payment activation gate resolved"
    );
    tracing::info!(
        enabled = emailer.is_enabled(),
        "transactional email resolved"
    );
    tracing::info!(
        enabled = mfa.is_enabled(),
        "admin multi-factor authentication resolved"
    );
    tracing::info!(trust_proxy, trust_cloudflare_header, "proxy trust resolved");
    tracing::info!(
        requests_per_minute = rate_limiter.requests_per_minute,
        app_is_production,
        allow_legacy_unpaid_checkout,
        public_storefront_enabled,
        public_prices_enabled,
        public_product_images_enabled,
        "public route configuration resolved"
    );
    tracing::info!(
        enabled = turnstile.is_enabled(),
        "turnstile bot protection resolved"
    );
    if app_is_production && !turnstile.is_enabled() {
        tracing::warn!(
            "APP_ENV=production is running without TURNSTILE_SECRET_KEY; public POST endpoints lack bot verification"
        );
    }
    let app = routes::build_router(
        AppState::with_payment_activation_mode(pool, payment_activation_mode)
            .with_emailer(emailer)
            .with_mfa(mfa)
            .with_trust_proxy(trust_proxy)
            .with_trust_cloudflare_header(trust_cloudflare_header)
            .with_app_is_production(app_is_production)
            .with_allow_legacy_unpaid_checkout(allow_legacy_unpaid_checkout)
            .with_public_storefront_enabled(public_storefront_enabled)
            .with_public_prices_enabled(public_prices_enabled)
            .with_public_product_images_enabled(public_product_images_enabled)
            .with_rate_limiter(rate_limiter)
            .with_turnstile(turnstile)
            .with_frontend_origin(frontend_origin_raw),
        frontend_origin,
    );

    let address: SocketAddr = format!("{app_host}:{app_port}").parse()?;
    let listener = match TcpListener::bind(address).await {
        Ok(listener) => listener,
        Err(error) if error.kind() == ErrorKind::AddrInUse && !app_is_production => {
            tracing::warn!(
                "{address} is already in use; selecting an available port automatically"
            );
            TcpListener::bind(SocketAddr::new(address.ip(), 0))
                .await
                .context("failed to bind to an available port")?
        }
        Err(error) => return Err(error).context("failed to bind API listener"),
    };
    let address = listener
        .local_addr()
        .context("failed to determine the API listener address")?;

    tracing::info!("Online Shopping API listening on http://{address}");
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown_signal())
    .await?;

    let _ = shutdown_tx.send(true);
    if tokio::time::timeout(Duration::from_secs(10), sweep_handle)
        .await
        .is_err()
    {
        tracing::warn!("timed out waiting for abandoned-order stock sweep to stop");
    }
    if let Some(handle) = outbox_handle
        && tokio::time::timeout(Duration::from_secs(10), handle)
            .await
            .is_err()
    {
        tracing::warn!("timed out waiting for email outbox worker to stop");
    }

    Ok(())
}

/// Periodically returns stock held by abandoned, never-paid orders using the 60-minute seeded
/// default. Setting `inventory.unpaid_release_minutes` to 0 keeps the ticker running but makes
/// each release pass a no-op.
fn spawn_abandoned_stock_sweep(
    pool: sqlx::PgPool,
    mut shutdown: tokio::sync::watch::Receiver<bool>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(Duration::from_secs(300));
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

        loop {
            tokio::select! {
                _ = ticker.tick() => {
                    match db::release_abandoned_order_stock(&pool).await {
                        Ok(0) => {}
                        Ok(released) => {
                            tracing::info!("released held stock for {released} abandoned order(s)");
                        }
                        Err(error) => {
                            tracing::warn!(%error, "abandoned-order stock sweep failed");
                        }
                    }
                }
                changed = shutdown.changed() => {
                    if changed.is_err() || *shutdown.borrow() {
                        tracing::info!("abandoned-order stock sweep stopping for shutdown");
                        break;
                    }
                }
            }
        }
    })
}

async fn shutdown_signal() {
    #[cfg(unix)]
    {
        let mut terminate =
            match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
                Ok(signal) => signal,
                Err(error) => {
                    tracing::warn!(%error, "unable to listen for SIGTERM; waiting for Ctrl-C");
                    wait_for_ctrl_c().await;
                    return;
                }
            };

        tokio::select! {
            () = wait_for_ctrl_c() => {},
            _ = terminate.recv() => tracing::info!("received SIGTERM, starting graceful shutdown"),
        }
    }

    #[cfg(not(unix))]
    wait_for_ctrl_c().await;
}

async fn wait_for_ctrl_c() {
    match tokio::signal::ctrl_c().await {
        Ok(()) => tracing::info!("received Ctrl-C, starting graceful shutdown"),
        Err(error) => tracing::error!(%error, "failed to listen for Ctrl-C"),
    }
}
