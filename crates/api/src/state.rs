use std::time::Duration;

use sqlx::PgPool;

use crate::config::Config;
use crate::rate_limit::RateLimiter;

#[derive(Clone)]
pub struct AppState {
    pub pool: PgPool,
    pub config: Config,
    pub auth_rate_limiter: RateLimiter,
}

impl AppState {
    pub fn new(pool: PgPool, config: Config) -> Self {
        let auth_rate_limiter = RateLimiter::new(
            config.auth_rate_limit_per_minute,
            Duration::from_secs(60),
        );
        Self {
            pool,
            config,
            auth_rate_limiter,
        }
    }
}
