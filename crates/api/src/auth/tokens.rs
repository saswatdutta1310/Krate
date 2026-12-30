use std::time::{SystemTime, UNIX_EPOCH};

use jsonwebtoken::{decode, encode, Algorithm, DecodingKey, EncodingKey, Header, Validation};
use rand::RngCore;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::error::ApiError;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AccessClaims {
    pub sub: Uuid,
    pub email: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub demo_id: Option<Uuid>,
    pub iat: i64,
    pub exp: i64,
}

pub fn current_unix_seconds() -> Result<i64, ApiError> {
    let dur = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| ApiError::internal("system clock error"))?;
    i64::try_from(dur.as_secs()).map_err(|_| ApiError::internal("timestamp overflow"))
}

pub fn issue_access_token(
    user_id: Uuid,
    email: &str,
    secret: &str,
    ttl_seconds: i64,
) -> Result<String, ApiError> {
    issue_scoped_access_token(user_id, email, None, secret, ttl_seconds)
}

pub fn issue_scoped_access_token(
    user_id: Uuid,
    email: &str,
    demo_id: Option<Uuid>,
    secret: &str,
    ttl_seconds: i64,
) -> Result<String, ApiError> {
    let now = current_unix_seconds()?;
    let claims = AccessClaims {
        sub: user_id,
        email: email.to_string(),
        demo_id,
        iat: now,
        exp: now + ttl_seconds,
    };
    encode(
        &Header::new(Algorithm::HS256),
        &claims,
        &EncodingKey::from_secret(secret.as_bytes()),
    )
    .map_err(|_| ApiError::internal("failed to sign access token"))
}

pub fn decode_access_token(token: &str, secret: &str) -> Result<AccessClaims, ApiError> {
    let mut validation = Validation::new(Algorithm::HS256);
    validation.leeway = 0;
    decode::<AccessClaims>(
        token,
        &DecodingKey::from_secret(secret.as_bytes()),
        &validation,
    )
    .map(|data| data.claims)
    .map_err(|_| ApiError::unauthorized("UNAUTHORIZED", "Access token is invalid or expired."))
}

pub fn generate_opaque_token() -> String {
    let mut bytes = [0u8; 32];
    rand::rngs::OsRng.fill_bytes(&mut bytes);
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn hash_refresh_token(raw_token: &str) -> Vec<u8> {
    let mut hasher = Sha256::new();
    hasher.update(raw_token.as_bytes());
    hasher.finalize().to_vec()
}
