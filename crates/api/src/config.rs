use std::net::SocketAddr;

#[derive(Debug, Clone)]
pub struct Config {
    pub database_url: String,
    pub api_addr: SocketAddr,
    pub jwt_secret: String,
    pub key_encryption_secret: String,
    pub psp_webhook_secret: String,
    pub access_token_ttl_seconds: i64,
    pub refresh_token_ttl_seconds: i64,
    pub auth_rate_limit_per_minute: usize,
}

impl Config {
    pub fn from_env() -> Result<Self, String> {
        let database_url = std::env::var("DATABASE_URL").unwrap_or_else(|_| {
            "postgres://stackcrate:stackcrate@localhost:5432/stackcrate".into()
        });
        let addr_raw = std::env::var("API_ADDR").unwrap_or_else(|_| "127.0.0.1:8080".into());
        let api_addr: SocketAddr = addr_raw
            .parse()
            .map_err(|e| format!("invalid API_ADDR '{addr_raw}': {e}"))?;
        let jwt_secret =
            std::env::var("JWT_SECRET").unwrap_or_else(|_| "dev-secret-change-me".into());
        let key_encryption_secret =
            std::env::var("KEY_ENCRYPTION_SECRET").unwrap_or_else(|_| jwt_secret.clone());
        let psp_webhook_secret =
            std::env::var("PSP_WEBHOOK_SECRET").unwrap_or_else(|_| "whsec_mock_dev".into());
        let access_token_ttl_seconds = parse_i64_env("ACCESS_TOKEN_TTL_SECONDS", 900)?;
        let refresh_token_ttl_seconds =
            parse_i64_env("REFRESH_TOKEN_TTL_SECONDS", 60 * 60 * 24 * 14)?;
        let auth_rate_limit_per_minute = parse_usize_env("AUTH_RATE_LIMIT_PER_MINUTE", 30)?;

        Ok(Self {
            database_url,
            api_addr,
            jwt_secret,
            key_encryption_secret,
            psp_webhook_secret,
            access_token_ttl_seconds,
            refresh_token_ttl_seconds,
            auth_rate_limit_per_minute,
        })
    }
}

fn parse_i64_env(key: &str, default: i64) -> Result<i64, String> {
    match std::env::var(key) {
        Ok(v) => v
            .parse::<i64>()
            .map_err(|e| format!("invalid {key} '{v}': {e}")),
        Err(_) => Ok(default),
    }
}

fn parse_usize_env(key: &str, default: usize) -> Result<usize, String> {
    match std::env::var(key) {
        Ok(v) => v
            .parse::<usize>()
            .map_err(|e| format!("invalid {key} '{v}': {e}")),
        Err(_) => Ok(default),
    }
}

#[cfg(test)]
mod tests {
    use super::Config;

    #[test]
    fn default_config_parses() {
        let cfg = Config::from_env().expect("default config");
        assert_eq!(cfg.access_token_ttl_seconds, 900);
        assert!(cfg.auth_rate_limit_per_minute > 0);
    }
}
