use domain::Money;
use psp::{AuthorizeRequest, CaptureRequest, ProviderPaymentStatus, PspError};
use sqlx::Row;
use uuid::Uuid;

use crate::error::ApiError;
use crate::inventory::reservation::release_reserved_key;
use crate::state::AppState;

use super::outbox::settle_captured_solo;

pub async fn reconcile_unknown_payments(state: &AppState) -> Result<usize, ApiError> {
    let rows = sqlx::query(
        "SELECT p.id AS payment_id, p.order_id, p.psp_payment_id, p.authorized_amount,
                trim(p.currency) AS currency, p.outbound_idempotency_key,
                o.seat_id, o.crate_id, c.max_seats
         FROM payments p
         JOIN orders o ON o.id = p.order_id
         JOIN crates c ON c.id = o.crate_id
         WHERE p.state = 'UNKNOWN'
         ORDER BY p.updated_at ASC
         LIMIT 50",
    )
    .fetch_all(&state.pool)
    .await
    .map_err(|_| ApiError::internal("failed to query unknown payments"))?;

    let mut reconciled = 0usize;
    for row in rows {
        let payment_id: Uuid = row
            .try_get("payment_id")
            .map_err(|_| ApiError::internal("invalid payment row"))?;
        let order_id: Uuid = row
            .try_get("order_id")
            .map_err(|_| ApiError::internal("invalid payment row"))?;
        let psp_payment_id: Option<String> = row
            .try_get("psp_payment_id")
            .map_err(|_| ApiError::internal("invalid payment row"))?;
        let authorized_amount: i64 = row
            .try_get("authorized_amount")
            .map_err(|_| ApiError::internal("invalid payment row"))?;
        let currency: String = row
            .try_get("currency")
            .map_err(|_| ApiError::internal("invalid payment row"))?;
        let outbound_key: String = row
            .try_get("outbound_idempotency_key")
            .map_err(|_| ApiError::internal("invalid payment row"))?;
        let seat_id: Uuid = row
            .try_get("seat_id")
            .map_err(|_| ApiError::internal("invalid payment row"))?;
        let crate_id: Uuid = row
            .try_get("crate_id")
            .map_err(|_| ApiError::internal("invalid payment row"))?;
        let max_seats: i32 = row
            .try_get("max_seats")
            .map_err(|_| ApiError::internal("invalid payment row"))?;

        let money = Money::try_new(authorized_amount, &currency)
            .map_err(|_| ApiError::internal("invalid money in payment row"))?;

        let provider_res = match psp_payment_id {
            Some(ref pid) => state.psp.lookup(pid).await,
            None => {
                let pm_token: Option<String> = sqlx::query_scalar(
                    "SELECT payload->>'payment_method_token'
                     FROM outbox
                     WHERE topic = 'checkout.solo.settle' AND (payload->>'payment_id')::uuid = $1
                     LIMIT 1",
                )
                .bind(payment_id)
                .fetch_optional(&state.pool)
                .await
                .map_err(|_| ApiError::internal("failed to read payment method token"))?;

                // Re-send authorize with the deterministic idempotency key to recover psp_payment_id.
                state
                    .psp
                    .authorize(AuthorizeRequest {
                        payment_method_token: pm_token.unwrap_or_else(|| "pm_tok_visa".into()),
                        amount: money.clone(),
                        idempotency_key: outbound_key,
                        hold_ttl_seconds: None,
                    })
                    .await
            }
        };

        let provider_payment = match provider_res {
            Ok(p) => p,
            Err(PspError::Timeout) => continue,
            Err(_) => {
                let mut tx = state
                    .pool
                    .begin()
                    .await
                    .map_err(|_| ApiError::internal("failed to begin reconcile fail tx"))?;
                sqlx::query(
                    "UPDATE payments SET state = 'FAILED', updated_at = clock_timestamp() WHERE id = $1",
                )
                .bind(payment_id)
                .execute(&mut *tx)
                .await
                .map_err(|_| ApiError::internal("failed to mark payment failed"))?;
                release_reserved_key(&mut tx, seat_id, &format!("reconcile:{payment_id}")).await?;
                tx.commit()
                    .await
                    .map_err(|_| ApiError::internal("failed to commit reconcile fail tx"))?;
                reconciled += 1;
                continue;
            }
        };

        match provider_payment.status {
            ProviderPaymentStatus::Authorized => {
                sqlx::query(
                    "UPDATE payments
                     SET state = 'AUTHORIZED', psp_payment_id = $2, updated_at = clock_timestamp()
                     WHERE id = $1",
                )
                .bind(payment_id)
                .bind(&provider_payment.psp_payment_id)
                .execute(&state.pool)
                .await
                .map_err(|_| {
                    ApiError::internal("failed to update reconciled authorized payment")
                })?;

                if max_seats == 1 {
                    if let Ok(captured) = state
                        .psp
                        .capture(CaptureRequest {
                            psp_payment_id: provider_payment.psp_payment_id.clone(),
                            amount: money,
                            idempotency_key: format!("capture:{payment_id}"),
                        })
                        .await
                    {
                        let cap_amount = captured
                            .captured_amount
                            .map(|m| m.amount)
                            .unwrap_or(authorized_amount);
                        settle_captured_solo(
                            state, payment_id, order_id, seat_id, crate_id, cap_amount,
                        )
                        .await?;
                    }
                }
                reconciled += 1;
            }
            ProviderPaymentStatus::Captured => {
                let cap_amount = provider_payment
                    .captured_amount
                    .map(|m| m.amount)
                    .unwrap_or(authorized_amount);
                sqlx::query(
                    "UPDATE payments SET psp_payment_id = COALESCE(psp_payment_id, $2) WHERE id = $1",
                )
                .bind(payment_id)
                .bind(&provider_payment.psp_payment_id)
                .execute(&state.pool)
                .await
                .map_err(|_| ApiError::internal("failed to persist psp_payment_id"))?;
                settle_captured_solo(state, payment_id, order_id, seat_id, crate_id, cap_amount)
                    .await?;
                reconciled += 1;
            }
            ProviderPaymentStatus::Voided => {
                let mut tx = state
                    .pool
                    .begin()
                    .await
                    .map_err(|_| ApiError::internal("failed to begin void reconcile tx"))?;
                sqlx::query(
                    "UPDATE payments SET state = 'VOIDED', updated_at = clock_timestamp() WHERE id = $1",
                )
                .bind(payment_id)
                .execute(&mut *tx)
                .await
                .map_err(|_| ApiError::internal("failed to mark payment voided"))?;
                release_reserved_key(&mut tx, seat_id, &format!("reconcile:{payment_id}")).await?;
                tx.commit()
                    .await
                    .map_err(|_| ApiError::internal("failed to commit void reconcile tx"))?;
                reconciled += 1;
            }
            ProviderPaymentStatus::Declined | ProviderPaymentStatus::Expired => {
                let mut tx = state
                    .pool
                    .begin()
                    .await
                    .map_err(|_| ApiError::internal("failed to begin decline reconcile tx"))?;
                sqlx::query(
                    "UPDATE payments SET state = 'FAILED', updated_at = clock_timestamp() WHERE id = $1",
                )
                .bind(payment_id)
                .execute(&mut *tx)
                .await
                .map_err(|_| ApiError::internal("failed to mark payment failed"))?;
                release_reserved_key(&mut tx, seat_id, &format!("reconcile:{payment_id}")).await?;
                tx.commit()
                    .await
                    .map_err(|_| ApiError::internal("failed to commit decline reconcile tx"))?;
                reconciled += 1;
            }
            ProviderPaymentStatus::Refunded => {
                sqlx::query(
                    "UPDATE payments SET state = 'REFUNDED', updated_at = clock_timestamp() WHERE id = $1",
                )
                .bind(payment_id)
                .execute(&state.pool)
                .await
                .map_err(|_| ApiError::internal("failed to mark payment refunded"))?;
                reconciled += 1;
            }
        }
    }

    Ok(reconciled)
}
