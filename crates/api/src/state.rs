use std::sync::Arc;
use std::time::Duration;

use mock_psp::MockPsp;
use psp::PaymentProvider;
use sqlx::PgPool;

use crate::config::Config;
use crate::rate_limit::RateLimiter;
use crate::realtime::RealtimeHub;

#[derive(Clone)]
pub struct AppState {
    pub pool: PgPool,
    pub config: Config,
    pub auth_rate_limiter: RateLimiter,
    pub psp: Arc<dyn PaymentProvider>,
    pub realtime: RealtimeHub,
}

impl AppState {
    pub fn new(pool: PgPool, config: Config) -> Self {
        let psp: Arc<dyn PaymentProvider> =
            Arc::new(MockPsp::with_webhook_secret(&config.psp_webhook_secret));
        Self::with_psp(pool, config, psp)
    }

    pub fn with_psp(pool: PgPool, config: Config, psp: Arc<dyn PaymentProvider>) -> Self {
        let auth_rate_limiter =
            RateLimiter::new(config.auth_rate_limit_per_minute, Duration::from_secs(60));
        let realtime = RealtimeHub::start(pool.clone());
        Self {
            pool,
            config,
            auth_rate_limiter,
            psp,
            realtime,
        }
    }
}
