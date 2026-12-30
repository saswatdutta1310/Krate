use axum::body::Bytes;
use axum::extract::State;
use axum::http::HeaderMap;
use axum::Json;
use psp::{verify_webhook_signature, ProviderPaymentStatus, WebhookPayload};
use serde::Serialize;
use sqlx::Row;
use uuid::Uuid;

use crate::error::ApiError;
use crate::inventory::reservation::{issue_reserved_key, release_reserved_key};
use crate::state::AppState;

#[derive(Debug, Serialize)]
pub struct WebhookAckDto {
    pub received: bool,
    pub deduplicated: bool,
}

pub async fn psp_webhook(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<WebhookAckDto>, ApiError> {
    let sig_header = headers
        .get("x-psp-signature")
        .and_then(|v| v.to_str().ok())
        .ok_or_else(|| {
            ApiError::unauthorized("MISSING_SIGNATURE", "Missing X-PSP-Signature header.")
        })?;

    verify_webhook_signature(&state.config.psp_webhook_secret, sig_header, &body).map_err(|_| {
        ApiError::unauthorized("INVALID_SIGNATURE", "Invalid webhook signature.")
    })?;

    let payload: WebhookPayload = serde_json::from_slice(&body)
        .map_err(|_| ApiError::bad_request("INVALID_WEBHOOK", "Malformed webhook JSON payload."))?;
    let payload_json = serde_json::to_value(&payload)
        .map_err(|_| ApiError::internal("failed to serialize webhook payload"))?;

    let mut tx = state
        .pool
        .begin()
        .await
        .map_err(|_| ApiError::internal("failed to begin webhook tx"))?;

    let inserted = sqlx::query(
        "INSERT INTO webhook_events (id, psp_event_id, event_type, payload)
         VALUES ($1, $2, $3, $4)
         ON CONFLICT (psp_event_id) DO NOTHING",
    )
    .bind(Uuid::new_v4())
    .bind(&payload.event_id)
    .bind(&payload.event_type)
    .bind(&payload_json)
    .execute(&mut *tx)
    .await
    .map_err(|_| ApiError::internal("failed to record webhook event"))?;

    if inserted.rows_affected() == 0 {
        tx.commit()
            .await
            .map_err(|_| ApiError::internal("failed to commit deduplicated webhook"))?;
        return Ok(Json(WebhookAckDto {
            received: true,
            deduplicated: true,
        }));
    }

    let payment_row = sqlx::query(
        "SELECT p.id, p.order_id, p.state, o.seat_id, o.crate_id
         FROM payments p
         JOIN orders o ON o.id = p.order_id
         WHERE p.psp_payment_id = $1
         FOR UPDATE OF p",
    )
    .bind(&payload.psp_payment_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|_| ApiError::internal("failed to lock payment for webhook"))?;

    if let Some(row) = payment_row {
        let payment_id: Uuid = row
            .try_get("id")
            .map_err(|_| ApiError::internal("invalid payment row"))?;
        let order_id: Uuid = row
            .try_get("order_id")
            .map_err(|_| ApiError::internal("invalid payment row"))?;
        let current_state: String = row
            .try_get("state")
            .map_err(|_| ApiError::internal("invalid payment row"))?;
        let seat_id: Uuid = row
            .try_get("seat_id")
            .map_err(|_| ApiError::internal("invalid payment row"))?;
        let crate_id: Uuid = row
            .try_get("crate_id")
            .map_err(|_| ApiError::internal("invalid payment row"))?;

        match payload.status {
            ProviderPaymentStatus::Authorized => {
                if matches!(current_state.as_str(), "AUTHORIZING" | "UNKNOWN") {
                    sqlx::query(
                        "UPDATE payments SET state = 'AUTHORIZED', updated_at = clock_timestamp() WHERE id = $1",
                    )
                    .bind(payment_id)
                    .execute(&mut *tx)
                    .await
                    .map_err(|_| ApiError::internal("failed to update payment to AUTHORIZED"))?;
                }
            }
            ProviderPaymentStatus::Captured => {
                if matches!(
                    current_state.as_str(),
                    "AUTHORIZING" | "AUTHORIZED" | "CAPTURING" | "UNKNOWN"
                ) {
                    sqlx::query(
                        "UPDATE payments
                         SET state = 'CAPTURED', captured_amount = $2, updated_at = clock_timestamp()
                         WHERE id = $1",
                    )
                    .bind(payment_id)
                    .bind(payload.amount)
                    .execute(&mut *tx)
                    .await
                    .map_err(|_| ApiError::internal("failed to update payment to CAPTURED"))?;

                    sqlx::query("UPDATE orders SET final_amount = $2 WHERE id = $1")
                        .bind(order_id)
                        .bind(payload.amount)
                        .execute(&mut *tx)
                        .await
                        .map_err(|_| ApiError::internal("failed to update order final_amount"))?;

                    sqlx::query(
                        "UPDATE crates SET state = 'COMPLETED', version = version + 1 WHERE id = $1",
                    )
                    .bind(crate_id)
                    .execute(&mut *tx)
                    .await
                    .map_err(|_| ApiError::internal("failed to complete crate"))?;

                    issue_reserved_key(&mut tx, seat_id, &format!("order:{order_id}")).await?;
                }
            }
            ProviderPaymentStatus::Voided => {
                if matches!(
                    current_state.as_str(),
                    "AUTHORIZING" | "AUTHORIZED" | "VOIDING" | "UNKNOWN"
                ) {
                    sqlx::query(
                        "UPDATE payments SET state = 'VOIDED', updated_at = clock_timestamp() WHERE id = $1",
                    )
                    .bind(payment_id)
                    .execute(&mut *tx)
                    .await
                    .map_err(|_| ApiError::internal("failed to update payment to VOIDED"))?;

                    release_reserved_key(&mut tx, seat_id, &format!("void:{payment_id}")).await?;
                }
            }
            ProviderPaymentStatus::Refunded => {
                if matches!(
                    current_state.as_str(),
                    "CAPTURED" | "REFUNDING" | "UNKNOWN"
                ) {
                    sqlx::query(
                        "UPDATE payments SET state = 'REFUNDED', updated_at = clock_timestamp() WHERE id = $1",
                    )
                    .bind(payment_id)
                    .execute(&mut *tx)
                    .await
                    .map_err(|_| ApiError::internal("failed to update payment to REFUNDED"))?;
                }
            }
            ProviderPaymentStatus::Declined | ProviderPaymentStatus::Expired => {
                if matches!(
                    current_state.as_str(),
                    "AUTHORIZING" | "CAPTURING" | "UNKNOWN"
                ) {
                    sqlx::query(
                        "UPDATE payments SET state = 'FAILED', updated_at = clock_timestamp() WHERE id = $1",
                    )
                    .bind(payment_id)
                    .execute(&mut *tx)
                    .await
                    .map_err(|_| ApiError::internal("failed to update payment to FAILED"))?;

                    release_reserved_key(&mut tx, seat_id, &format!("fail:{payment_id}")).await?;
                }
            }
        }
    }

    sqlx::query(
        "UPDATE webhook_events SET processed_at = clock_timestamp() WHERE psp_event_id = $1",
    )
    .bind(&payload.event_id)
    .execute(&mut *tx)
    .await
    .map_err(|_| ApiError::internal("failed to mark webhook processed"))?;

    tx.commit()
        .await
        .map_err(|_| ApiError::internal("failed to commit webhook processing"))?;

    Ok(Json(WebhookAckDto {
        received: true,
        deduplicated: false,
    }))
}
