use domain::Money;
use psp::{AuthorizeRequest, CaptureRequest, PspError};
use serde::{Deserialize, Serialize};
use sqlx::Row;
use uuid::Uuid;

use crate::error::ApiError;
use crate::inventory::reservation::{issue_reserved_key, release_reserved_key};
use crate::state::AppState;

#[derive(Debug, Serialize, Deserialize)]
pub struct SoloSettlePayload {
    pub payment_id: Uuid,
    pub order_id: Uuid,
    pub seat_id: Uuid,
    pub crate_id: Uuid,
    pub payment_method_token: String,
    pub amount: i64,
    pub currency: String,
}

async fn mark_outbox_done(state: &AppState, outbox_id: i64) -> Result<(), ApiError> {
    sqlx::query("UPDATE outbox SET state = 'DONE' WHERE id = $1")
        .bind(outbox_id)
        .execute(&state.pool)
        .await
        .map_err(|_| ApiError::internal("failed to mark outbox job done"))?;
    Ok(())
}

async fn mark_payment_unknown(state: &AppState, payment_id: Uuid) -> Result<(), ApiError> {
    sqlx::query(
        "UPDATE payments
         SET state = 'UNKNOWN', updated_at = clock_timestamp()
         WHERE id = $1",
    )
    .bind(payment_id)
    .execute(&state.pool)
    .await
    .map_err(|_| ApiError::internal("failed to mark payment unknown"))?;
    Ok(())
}

async fn fail_solo_payment(
    state: &AppState,
    payment_id: Uuid,
    seat_id: Uuid,
    crate_id: Uuid,
) -> Result<(), ApiError> {
    let mut tx = state
        .pool
        .begin()
        .await
        .map_err(|_| ApiError::internal("failed to begin failure tx"))?;

    sqlx::query(
        "UPDATE payments
         SET state = 'FAILED', updated_at = clock_timestamp()
         WHERE id = $1",
    )
    .bind(payment_id)
    .execute(&mut *tx)
    .await
    .map_err(|_| ApiError::internal("failed to mark payment failed"))?;

    release_reserved_key(&mut tx, seat_id, &format!("fail:{payment_id}")).await?;

    sqlx::query(
        "UPDATE crate_seats SET status = 'DROPPED', left_at = clock_timestamp() WHERE id = $1",
    )
    .bind(seat_id)
    .execute(&mut *tx)
    .await
    .map_err(|_| ApiError::internal("failed to drop seat"))?;

    sqlx::query("UPDATE crates SET state = 'FAILED', version = version + 1 WHERE id = $1")
        .bind(crate_id)
        .execute(&mut *tx)
        .await
        .map_err(|_| ApiError::internal("failed to mark crate failed"))?;

    tx.commit()
        .await
        .map_err(|_| ApiError::internal("failed to commit failure tx"))?;
    Ok(())
}

pub async fn settle_captured_solo(
    state: &AppState,
    payment_id: Uuid,
    order_id: Uuid,
    seat_id: Uuid,
    crate_id: Uuid,
    captured_amount: i64,
) -> Result<(), ApiError> {
    let mut tx = state
        .pool
        .begin()
        .await
        .map_err(|_| ApiError::internal("failed to begin capture tx"))?;

    sqlx::query(
        "UPDATE payments
         SET state = 'CAPTURED', captured_amount = $2, updated_at = clock_timestamp()
         WHERE id = $1",
    )
    .bind(payment_id)
    .bind(captured_amount)
    .execute(&mut *tx)
    .await
    .map_err(|_| ApiError::internal("failed to update captured payment"))?;

    sqlx::query("UPDATE orders SET final_amount = $2 WHERE id = $1")
        .bind(order_id)
        .bind(captured_amount)
        .execute(&mut *tx)
        .await
        .map_err(|_| ApiError::internal("failed to update order final_amount"))?;

    sqlx::query("UPDATE crates SET state = 'COMPLETED', version = version + 1 WHERE id = $1")
        .bind(crate_id)
        .execute(&mut *tx)
        .await
        .map_err(|_| ApiError::internal("failed to complete crate"))?;

    issue_reserved_key(&mut tx, seat_id, &format!("order:{order_id}")).await?;

    tx.commit()
        .await
        .map_err(|_| ApiError::internal("failed to commit capture tx"))?;
    Ok(())
}

pub async fn process_outbox_once(state: &AppState) -> Result<usize, ApiError> {
    let mut tx = state
        .pool
        .begin()
        .await
        .map_err(|_| ApiError::internal("failed to begin outbox claim tx"))?;

    let rows = sqlx::query(
        "SELECT id, topic, payload
         FROM outbox
         WHERE state = 'PENDING' AND available_at <= clock_timestamp()
         ORDER BY id ASC
         LIMIT 10
         FOR UPDATE SKIP LOCKED",
    )
    .fetch_all(&mut *tx)
    .await
    .map_err(|_| ApiError::internal("failed to claim outbox jobs"))?;

    let mut jobs = Vec::with_capacity(rows.len());
    for row in rows {
        let id: i64 = row
            .try_get("id")
            .map_err(|_| ApiError::internal("invalid outbox row"))?;
        let topic: String = row
            .try_get("topic")
            .map_err(|_| ApiError::internal("invalid outbox row"))?;
        let payload: serde_json::Value = row
            .try_get("payload")
            .map_err(|_| ApiError::internal("invalid outbox row"))?;

        sqlx::query("UPDATE outbox SET state = 'LOCKED', attempts = attempts + 1 WHERE id = $1")
            .bind(id)
            .execute(&mut *tx)
            .await
            .map_err(|_| ApiError::internal("failed to lock outbox job"))?;

        jobs.push((id, topic, payload));
    }

    tx.commit()
        .await
        .map_err(|_| ApiError::internal("failed to commit outbox claim"))?;

    let processed = jobs.len();
    for (job_id, topic, payload_val) in jobs {
        execute_outbox_job(state, job_id, &topic, payload_val).await?;
    }

    Ok(processed)
}

pub async fn process_outbox_job(state: &AppState, outbox_id: i64) -> Result<(), ApiError> {
    let mut tx = state
        .pool
        .begin()
        .await
        .map_err(|_| ApiError::internal("failed to begin outbox job claim tx"))?;

    let row = sqlx::query(
        "SELECT id, topic, payload
         FROM outbox
         WHERE id = $1 AND state = 'PENDING'
         FOR UPDATE SKIP LOCKED",
    )
    .bind(outbox_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|_| ApiError::internal("failed to claim outbox job"))?;

    let Some(row) = row else {
        tx.commit()
            .await
            .map_err(|_| ApiError::internal("failed to commit empty outbox claim"))?;
        return Ok(());
    };

    let topic: String = row
        .try_get("topic")
        .map_err(|_| ApiError::internal("invalid outbox row"))?;
    let payload: serde_json::Value = row
        .try_get("payload")
        .map_err(|_| ApiError::internal("invalid outbox row"))?;

    sqlx::query("UPDATE outbox SET state = 'LOCKED', attempts = attempts + 1 WHERE id = $1")
        .bind(outbox_id)
        .execute(&mut *tx)
        .await
        .map_err(|_| ApiError::internal("failed to lock outbox job"))?;

    tx.commit()
        .await
        .map_err(|_| ApiError::internal("failed to commit outbox job claim"))?;

    execute_outbox_job(state, outbox_id, &topic, payload).await
}

async fn execute_outbox_job(
    state: &AppState,
    job_id: i64,
    topic: &str,
    payload_val: serde_json::Value,
) -> Result<(), ApiError> {
    if topic != "checkout.solo.settle" {
        mark_outbox_done(state, job_id).await?;
        return Ok(());
    }
    let payload: SoloSettlePayload = serde_json::from_value(payload_val)
        .map_err(|_| ApiError::internal("corrupt solo settle payload"))?;
    let money = Money::try_new(payload.amount, &payload.currency)
        .map_err(|_| ApiError::internal("invalid money in outbox payload"))?;

    // External PSP authorize call happens strictly outside any open DB transaction.
    let auth_res = state
        .psp
        .authorize(AuthorizeRequest {
            payment_method_token: payload.payment_method_token.clone(),
            amount: money.clone(),
            idempotency_key: format!("authorize:{}", payload.payment_id),
            hold_ttl_seconds: None,
        })
        .await;

    let psp_payment = match auth_res {
        Ok(p) => p,
        Err(PspError::Timeout) => {
            mark_payment_unknown(state, payload.payment_id).await?;
            mark_outbox_done(state, job_id).await?;
            return Ok(());
        }
        Err(_) => {
            fail_solo_payment(state, payload.payment_id, payload.seat_id, payload.crate_id).await?;
            mark_outbox_done(state, job_id).await?;
            return Ok(());
        }
    };

    sqlx::query(
        "UPDATE payments
         SET state = 'AUTHORIZED', psp_payment_id = $2, updated_at = clock_timestamp()
         WHERE id = $1",
    )
    .bind(payload.payment_id)
    .bind(&psp_payment.psp_payment_id)
    .execute(&state.pool)
    .await
    .map_err(|_| ApiError::internal("failed to save psp_payment_id"))?;

    let cap_res = state
        .psp
        .capture(CaptureRequest {
            psp_payment_id: psp_payment.psp_payment_id.clone(),
            amount: money,
            idempotency_key: format!("capture:{}", payload.payment_id),
        })
        .await;

    match cap_res {
        Ok(captured) => {
            let cap_amount = captured
                .captured_amount
                .map(|m| m.amount)
                .unwrap_or(payload.amount);
            settle_captured_solo(
                state,
                payload.payment_id,
                payload.order_id,
                payload.seat_id,
                payload.crate_id,
                cap_amount,
            )
            .await?;
        }
        Err(PspError::Timeout) => {
            mark_payment_unknown(state, payload.payment_id).await?;
        }
        Err(_) => {
            fail_solo_payment(state, payload.payment_id, payload.seat_id, payload.crate_id).await?;
        }
    }

    mark_outbox_done(state, job_id).await?;
    Ok(())
}
