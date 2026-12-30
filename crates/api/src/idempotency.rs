use axum::http::{HeaderMap, StatusCode};
use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use sqlx::{PgConnection, Row};
use uuid::Uuid;

use crate::error::ApiError;

pub enum IdempotencyOutcome {
    Proceed,
    Replay { status: StatusCode, body: Value },
}

pub fn require_idempotency_key(headers: &HeaderMap) -> Result<String, ApiError> {
    headers
        .get("idempotency-key")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.len() <= 128)
        .map(str::to_string)
        .ok_or_else(|| {
            ApiError::bad_request(
                "MISSING_IDEMPOTENCY_KEY",
                "Missing required Idempotency-Key header.",
            )
        })
}

pub fn hash_request_body(body: &[u8]) -> Vec<u8> {
    Sha256::digest(body).to_vec()
}

pub async fn begin_idempotent(
    conn: &mut PgConnection,
    user_id: Uuid,
    idempotency_key: &str,
    request_hash: &[u8],
) -> Result<IdempotencyOutcome, ApiError> {
    let existing = sqlx::query(
        "SELECT request_hash, state, response_status, response_body
         FROM idempotency_keys
         WHERE user_id = $1 AND idempotency_key = $2
         FOR UPDATE",
    )
    .bind(user_id)
    .bind(idempotency_key)
    .fetch_optional(&mut *conn)
    .await
    .map_err(|_| ApiError::internal("failed to query idempotency key"))?;

    if let Some(row) = existing {
        let stored_hash: Vec<u8> = row
            .try_get("request_hash")
            .map_err(|_| ApiError::internal("invalid idempotency row"))?;
        if stored_hash != request_hash {
            return Err(ApiError::unprocessable(
                "IDEMPOTENCY_MISMATCH",
                "Idempotency-Key was already used with a different request payload.",
                vec![],
            ));
        }

        let state: String = row
            .try_get("state")
            .map_err(|_| ApiError::internal("invalid idempotency row"))?;
        if state == "IN_PROGRESS" {
            return Err(ApiError::conflict(
                "IDEMPOTENCY_IN_FLIGHT",
                "A request with this Idempotency-Key is still running.",
            ));
        }

        let status_code: i32 = row
            .try_get("response_status")
            .map_err(|_| ApiError::internal("invalid idempotency row"))?;
        let body: Value = row
            .try_get("response_body")
            .map_err(|_| ApiError::internal("invalid idempotency row"))?;
        let status = StatusCode::from_u16(u16::try_from(status_code).unwrap_or(200))
            .unwrap_or(StatusCode::OK);
        return Ok(IdempotencyOutcome::Replay { status, body });
    }

    sqlx::query(
        "INSERT INTO idempotency_keys (user_id, idempotency_key, request_hash, state, expires_at)
         VALUES ($1, $2, $3, 'IN_PROGRESS', clock_timestamp() + INTERVAL '24 hours')",
    )
    .bind(user_id)
    .bind(idempotency_key)
    .bind(request_hash)
    .execute(&mut *conn)
    .await
    .map_err(|_| ApiError::internal("failed to reserve idempotency key"))?;

    Ok(IdempotencyOutcome::Proceed)
}

pub async fn complete_idempotent<T: Serialize>(
    conn: &mut PgConnection,
    user_id: Uuid,
    idempotency_key: &str,
    status: StatusCode,
    payload: &T,
) -> Result<Value, ApiError> {
    let payload_json =
        serde_json::to_value(payload).map_err(|_| ApiError::internal("json encode error"))?;
    let status_i32 = i32::from(status.as_u16());

    sqlx::query(
        "UPDATE idempotency_keys
         SET state = 'COMPLETED', response_status = $3, response_body = $4
         WHERE user_id = $1 AND idempotency_key = $2",
    )
    .bind(user_id)
    .bind(idempotency_key)
    .bind(status_i32)
    .bind(&payload_json)
    .execute(&mut *conn)
    .await
    .map_err(|_| ApiError::internal("failed to complete idempotency key"))?;

    Ok(payload_json)
}
