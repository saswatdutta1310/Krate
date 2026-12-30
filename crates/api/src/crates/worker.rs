use domain::crate_sm::IN_FLIGHT_GRACE_SECONDS;
use domain::{
    decide_partial_capture, CaptureDecision, CaptureOutcome, CrateEvent, CrateState, Money,
    SeatCaptureResult,
};
use psp::{CaptureRequest, PspError, RefundRequest, VoidRequest};
use sqlx::{PgPool, Row};
use uuid::Uuid;

use crate::audit::record_audit_event;
use crate::crates::{build_price_schedule, load_crate_tiers};
use crate::error::ApiError;
use crate::inventory::reservation::{issue_reserved_key, release_reserved_key};
use crate::realtime::notify_crate_updated;
use crate::state::AppState;

pub async fn lock_filled_and_due_crates(pool: &PgPool) -> Result<Vec<Uuid>, ApiError> {
    let grace_secs = i64::try_from(IN_FLIGHT_GRACE_SECONDS).unwrap_or(60);

    let candidate_ids: Vec<Uuid> = sqlx::query_scalar(
        "SELECT c.id
         FROM crates c
         WHERE c.demo_id IS NULL
           AND c.state = 'OPEN'
           AND (
               (
                   SELECT COUNT(*)::bigint
                   FROM crate_seats cs
                   JOIN orders o ON o.seat_id = cs.id
                   JOIN payments p ON p.order_id = o.id
                   WHERE cs.crate_id = c.id
                     AND cs.status = 'ACTIVE'
                     AND p.state = 'AUTHORIZED'
               ) >= c.max_seats
               OR c.expires_at <= clock_timestamp()
           )
         ORDER BY c.expires_at ASC, c.id ASC
         LIMIT 50",
    )
    .fetch_all(pool)
    .await
    .map_err(|_| ApiError::internal("failed to query filled/due crates"))?;

    let mut locked_ids = Vec::new();

    for crate_id in candidate_ids {
        let mut tx = pool
            .begin()
            .await
            .map_err(|_| ApiError::internal("failed to begin lock crate tx"))?;

        let row = sqlx::query(
            "SELECT state, min_seats, max_seats,
                    expires_at <= clock_timestamp() AS is_due,
                    expires_at + ($2 * INTERVAL '1 second') <= clock_timestamp() AS past_grace
             FROM crates
             WHERE id = $1 AND demo_id IS NULL AND state = 'OPEN'
             FOR UPDATE SKIP LOCKED",
        )
        .bind(crate_id)
        .bind(grace_secs)
        .fetch_optional(&mut *tx)
        .await
        .map_err(|_| ApiError::internal("failed to lock candidate crate"))?;

        let Some(row) = row else {
            tx.commit()
                .await
                .map_err(|_| ApiError::internal("failed to commit skipped lock tx"))?;
            continue;
        };

        let min_seats: i32 = row
            .try_get("min_seats")
            .map_err(|_| ApiError::internal("invalid crate row"))?;
        let max_seats: i32 = row
            .try_get("max_seats")
            .map_err(|_| ApiError::internal("invalid crate row"))?;
        let is_due: bool = row
            .try_get("is_due")
            .map_err(|_| ApiError::internal("invalid crate row"))?;
        let past_grace: bool = row
            .try_get("past_grace")
            .map_err(|_| ApiError::internal("invalid crate row"))?;

        let authorized_seats: i64 = sqlx::query_scalar(
            "SELECT COUNT(*)::bigint
             FROM crate_seats cs
             JOIN orders o ON o.seat_id = cs.id
             JOIN payments p ON p.order_id = o.id
             WHERE cs.crate_id = $1 AND cs.status = 'ACTIVE' AND p.state = 'AUTHORIZED'",
        )
        .bind(crate_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(|_| ApiError::internal("failed to count authorized seats"))?;

        let authorizing_seats: i64 = sqlx::query_scalar(
            "SELECT COUNT(*)::bigint
             FROM crate_seats cs
             JOIN orders o ON o.seat_id = cs.id
             JOIN payments p ON p.order_id = o.id
             WHERE cs.crate_id = $1 AND cs.status = 'ACTIVE' AND p.state = 'AUTHORIZING'",
        )
        .bind(crate_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(|_| ApiError::internal("failed to count authorizing seats"))?;

        let auth_u32 = u32::try_from(authorized_seats).unwrap_or(0);
        let min_u32 = u32::try_from(min_seats).unwrap_or(1);
        let max_u32 = u32::try_from(max_seats).unwrap_or(1);

        let next_state = if auth_u32 >= max_u32 {
            CrateState::Open
                .transition(CrateEvent::SeatAuthorized {
                    authorized_seats: auth_u32,
                    max_seats: max_u32,
                })
                .map_err(|e| ApiError::internal(format!("invalid crate transition: {e}")))?
        } else if is_due && (authorizing_seats == 0 || past_grace) {
            CrateState::Open
                .transition(CrateEvent::DeadlineReached {
                    authorized_seats: auth_u32,
                    min_seats: min_u32,
                })
                .map_err(|e| ApiError::internal(format!("invalid crate transition: {e}")))?
        } else {
            CrateState::Open
        };

        if next_state == CrateState::Locked {
            sqlx::query("UPDATE crates SET state = 'LOCKED', version = version + 1 WHERE id = $1")
                .bind(crate_id)
                .execute(&mut *tx)
                .await
                .map_err(|_| ApiError::internal("failed to lock crate"))?;
            record_audit_event(
                &mut tx,
                None,
                "crate",
                &crate_id.to_string(),
                "crate.locked",
                serde_json::json!({ "state": "LOCKED", "authorized_seats": authorized_seats }),
            )
            .await?;
            notify_crate_updated(&mut tx, crate_id).await?;
            locked_ids.push(crate_id);
        }

        tx.commit()
            .await
            .map_err(|_| ApiError::internal("failed to commit lock crate tx"))?;
    }

    Ok(locked_ids)
}

pub async fn expire_unfilled_crates(state: &AppState) -> Result<Vec<Uuid>, ApiError> {
    let grace_secs = i64::try_from(IN_FLIGHT_GRACE_SECONDS).unwrap_or(60);

    let candidate_ids: Vec<Uuid> = sqlx::query_scalar(
        "SELECT id
         FROM crates
         WHERE demo_id IS NULL
           AND state = 'OPEN'
           AND expires_at <= clock_timestamp()
         ORDER BY expires_at ASC, id ASC
         LIMIT 50",
    )
    .fetch_all(&state.pool)
    .await
    .map_err(|_| ApiError::internal("failed to query due crates"))?;

    let mut expired_ids = Vec::new();
    let mut to_void = Vec::new();

    for crate_id in candidate_ids {
        let mut tx = state
            .pool
            .begin()
            .await
            .map_err(|_| ApiError::internal("failed to begin expire crate tx"))?;

        let row = sqlx::query(
            "SELECT min_seats,
                    expires_at <= clock_timestamp() AS is_due,
                    expires_at + ($2 * INTERVAL '1 second') <= clock_timestamp() AS past_grace
             FROM crates
             WHERE id = $1 AND demo_id IS NULL AND state = 'OPEN'
             FOR UPDATE SKIP LOCKED",
        )
        .bind(crate_id)
        .bind(grace_secs)
        .fetch_optional(&mut *tx)
        .await
        .map_err(|_| ApiError::internal("failed to lock due crate"))?;

        let Some(row) = row else {
            tx.commit()
                .await
                .map_err(|_| ApiError::internal("failed to commit skipped expire tx"))?;
            continue;
        };

        let min_seats: i32 = row
            .try_get("min_seats")
            .map_err(|_| ApiError::internal("invalid crate row"))?;
        let is_due: bool = row
            .try_get("is_due")
            .map_err(|_| ApiError::internal("invalid crate row"))?;
        let past_grace: bool = row
            .try_get("past_grace")
            .map_err(|_| ApiError::internal("invalid crate row"))?;

        let authorized_seats: i64 = sqlx::query_scalar(
            "SELECT COUNT(*)::bigint
             FROM crate_seats cs
             JOIN orders o ON o.seat_id = cs.id
             JOIN payments p ON p.order_id = o.id
             WHERE cs.crate_id = $1 AND cs.status = 'ACTIVE' AND p.state = 'AUTHORIZED'",
        )
        .bind(crate_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(|_| ApiError::internal("failed to count authorized seats"))?;

        let authorizing_seats: i64 = sqlx::query_scalar(
            "SELECT COUNT(*)::bigint
             FROM crate_seats cs
             JOIN orders o ON o.seat_id = cs.id
             JOIN payments p ON p.order_id = o.id
             WHERE cs.crate_id = $1 AND cs.status = 'ACTIVE' AND p.state = 'AUTHORIZING'",
        )
        .bind(crate_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(|_| ApiError::internal("failed to count authorizing seats"))?;

        if !is_due || (authorizing_seats > 0 && !past_grace) {
            tx.commit()
                .await
                .map_err(|_| ApiError::internal("failed to commit grace wait tx"))?;
            continue;
        }

        let next_state = CrateState::Open
            .transition(CrateEvent::DeadlineReached {
                authorized_seats: u32::try_from(authorized_seats).unwrap_or(0),
                min_seats: u32::try_from(min_seats).unwrap_or(1),
            })
            .map_err(|e| ApiError::internal(format!("invalid crate transition: {e}")))?;

        if next_state != CrateState::Expired {
            tx.commit()
                .await
                .map_err(|_| ApiError::internal("failed to commit non-expired tx"))?;
            continue;
        }

        sqlx::query("UPDATE crates SET state = 'EXPIRED', version = version + 1 WHERE id = $1")
            .bind(crate_id)
            .execute(&mut *tx)
            .await
            .map_err(|_| ApiError::internal("failed to mark crate expired"))?;
        record_audit_event(
            &mut tx,
            None,
            "crate",
            &crate_id.to_string(),
            "crate.expired",
            serde_json::json!({ "state": "EXPIRED", "authorized_seats": authorized_seats }),
        )
        .await?;
        notify_crate_updated(&mut tx, crate_id).await?;

        let seat_rows = sqlx::query(
            "SELECT cs.id AS seat_id, p.id AS payment_id, p.state AS payment_state, p.psp_payment_id
             FROM crate_seats cs
             JOIN orders o ON o.seat_id = cs.id
             JOIN payments p ON p.order_id = o.id
             WHERE cs.crate_id = $1 AND cs.status = 'ACTIVE'
             FOR UPDATE OF cs",
        )
        .bind(crate_id)
        .fetch_all(&mut *tx)
        .await
        .map_err(|_| ApiError::internal("failed to load seats for expiry"))?;

        for srow in seat_rows {
            let seat_id: Uuid = srow
                .try_get("seat_id")
                .map_err(|_| ApiError::internal("invalid seat row"))?;
            let payment_id: Uuid = srow
                .try_get("payment_id")
                .map_err(|_| ApiError::internal("invalid seat row"))?;
            let payment_state: String = srow
                .try_get("payment_state")
                .map_err(|_| ApiError::internal("invalid seat row"))?;
            let psp_payment_id: Option<String> = srow
                .try_get("psp_payment_id")
                .map_err(|_| ApiError::internal("invalid seat row"))?;

            sqlx::query(
                "UPDATE crate_seats
                 SET status = 'DROPPED', license_key_id = NULL, left_at = clock_timestamp()
                 WHERE id = $1",
            )
            .bind(seat_id)
            .execute(&mut *tx)
            .await
            .map_err(|_| ApiError::internal("failed to drop expired seat"))?;

            release_reserved_key(&mut tx, seat_id, &format!("expire-crate:{crate_id}")).await?;

            if payment_state == "AUTHORIZED" {
                sqlx::query(
                    "UPDATE payments SET state = 'VOIDING', updated_at = clock_timestamp() WHERE id = $1",
                )
                .bind(payment_id)
                .execute(&mut *tx)
                .await
                .map_err(|_| ApiError::internal("failed to mark payment voiding"))?;
                if let Some(psp_id) = psp_payment_id {
                    to_void.push((payment_id, psp_id));
                }
            } else if payment_state == "AUTHORIZING" {
                sqlx::query(
                    "UPDATE payments SET state = 'VOIDED', updated_at = clock_timestamp() WHERE id = $1",
                )
                .bind(payment_id)
                .execute(&mut *tx)
                .await
                .map_err(|_| ApiError::internal("failed to mark payment voided"))?;
            }
        }

        tx.commit()
            .await
            .map_err(|_| ApiError::internal("failed to commit expire crate tx"))?;
        expired_ids.push(crate_id);
    }

    for (pid, psp_id) in to_void {
        let res = state
            .psp
            .void(VoidRequest {
                psp_payment_id: psp_id,
                idempotency_key: format!("void:{pid}"),
            })
            .await;
        let next = if res.is_ok() { "VOIDED" } else { "UNKNOWN" };
        sqlx::query("UPDATE payments SET state = $2, updated_at = clock_timestamp() WHERE id = $1")
            .bind(pid)
            .bind(next)
            .execute(&state.pool)
            .await
            .map_err(|_| ApiError::internal("failed to finalize voided payment"))?;
    }

    Ok(expired_ids)
}

pub async fn capture_locked_crates(state: &AppState) -> Result<Vec<Uuid>, ApiError> {
    // 1. Transition LOCKED crates to CAPTURING.
    let locked_ids: Vec<Uuid> = sqlx::query_scalar(
        "SELECT id FROM crates WHERE demo_id IS NULL AND state = 'LOCKED' ORDER BY id ASC LIMIT 50",
    )
    .fetch_all(&state.pool)
    .await
    .map_err(|_| ApiError::internal("failed to query locked crates"))?;

    for crate_id in locked_ids {
        let mut tx = state
            .pool
            .begin()
            .await
            .map_err(|_| ApiError::internal("failed to begin start capture tx"))?;

        let row = sqlx::query(
            "SELECT state FROM crates WHERE id = $1 AND state = 'LOCKED' FOR UPDATE SKIP LOCKED",
        )
        .bind(crate_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(|_| ApiError::internal("failed to lock crate for capture"))?;

        if row.is_some() {
            CrateState::Locked
                .transition(CrateEvent::StartCapture)
                .map_err(|e| ApiError::internal(format!("invalid transition: {e}")))?;
            sqlx::query(
                "UPDATE crates SET state = 'CAPTURING', version = version + 1 WHERE id = $1",
            )
            .bind(crate_id)
            .execute(&mut *tx)
            .await
            .map_err(|_| ApiError::internal("failed to transition crate to CAPTURING"))?;
            record_audit_event(
                &mut tx,
                None,
                "crate",
                &crate_id.to_string(),
                "crate.capturing",
                serde_json::json!({ "state": "CAPTURING" }),
            )
            .await?;
            notify_crate_updated(&mut tx, crate_id).await?;
        }

        tx.commit()
            .await
            .map_err(|_| ApiError::internal("failed to commit start capture tx"))?;
    }

    // 2. Process all CAPTURING crates (including any resumed after a worker restart).
    let capturing_ids: Vec<Uuid> = sqlx::query_scalar(
        "SELECT id FROM crates WHERE demo_id IS NULL AND state = 'CAPTURING' ORDER BY id ASC LIMIT 50",
    )
    .fetch_all(&state.pool)
    .await
    .map_err(|_| ApiError::internal("failed to query capturing crates"))?;

    let mut settled_ids = Vec::new();

    for crate_id in capturing_ids {
        let mut conn = state
            .pool
            .acquire()
            .await
            .map_err(|_| ApiError::internal("failed to acquire db connection"))?;

        let crate_row = sqlx::query(
            "SELECT min_seats, price_version_id FROM crates WHERE id = $1 AND state = 'CAPTURING'",
        )
        .bind(crate_id)
        .fetch_optional(&mut *conn)
        .await
        .map_err(|_| ApiError::internal("failed to load capturing crate"))?;

        let Some(crate_row) = crate_row else {
            continue;
        };
        let min_seats: i32 = crate_row
            .try_get("min_seats")
            .map_err(|_| ApiError::internal("invalid crate row"))?;
        let price_version_id: Uuid = crate_row
            .try_get("price_version_id")
            .map_err(|_| ApiError::internal("invalid crate row"))?;

        let tiers = load_crate_tiers(&mut conn, price_version_id).await?;
        let schedule = build_price_schedule(&tiers)?;

        let seat_rows = sqlx::query(
            "SELECT cs.id AS seat_id, o.id AS order_id, o.authorized_amount,
                    trim(o.currency) AS currency, p.id AS payment_id,
                    p.state AS payment_state, p.psp_payment_id
             FROM crate_seats cs
             JOIN orders o ON o.seat_id = cs.id
             JOIN payments p ON p.order_id = o.id
             WHERE cs.crate_id = $1 AND cs.status = 'ACTIVE'
             ORDER BY cs.joined_at ASC, cs.id ASC",
        )
        .bind(crate_id)
        .fetch_all(&mut *conn)
        .await
        .map_err(|_| ApiError::internal("failed to load capturing seats"))?;

        if seat_rows.is_empty() {
            continue;
        }

        let locked_count = u32::try_from(seat_rows.len()).unwrap_or(1);
        let final_unit_price = schedule
            .price_for_seats(locked_count)
            .map_err(|e| ApiError::internal(format!("failed to compute final price: {e}")))?;

        drop(conn);

        // Capture each AUTHORIZED / CAPTURING seat outside any open transaction.
        let mut all_resolved = true;
        let mut seat_results = Vec::with_capacity(seat_rows.len());

        for srow in &seat_rows {
            let seat_id: Uuid = srow
                .try_get("seat_id")
                .map_err(|_| ApiError::internal("invalid seat row"))?;
            let order_id: Uuid = srow
                .try_get("order_id")
                .map_err(|_| ApiError::internal("invalid seat row"))?;
            let authorized_amount: i64 = srow
                .try_get("authorized_amount")
                .map_err(|_| ApiError::internal("invalid seat row"))?;
            let currency: String = srow
                .try_get("currency")
                .map_err(|_| ApiError::internal("invalid seat row"))?;
            let payment_id: Uuid = srow
                .try_get("payment_id")
                .map_err(|_| ApiError::internal("invalid seat row"))?;
            let payment_state: String = srow
                .try_get("payment_state")
                .map_err(|_| ApiError::internal("invalid seat row"))?;
            let psp_payment_id: Option<String> = srow
                .try_get("psp_payment_id")
                .map_err(|_| ApiError::internal("invalid seat row"))?;

            let auth_money = Money::try_new(authorized_amount, &currency)
                .map_err(|e| ApiError::internal(format!("invalid money: {e}")))?;

            let outcome = match payment_state.as_str() {
                "CAPTURED" => CaptureOutcome::Captured,
                "FAILED" => CaptureOutcome::Failed,
                "AUTHORIZED" | "CAPTURING" => {
                    sqlx::query(
                        "UPDATE payments SET state = 'CAPTURING', updated_at = clock_timestamp()
                         WHERE id = $1 AND state = 'AUTHORIZED'",
                    )
                    .bind(payment_id)
                    .execute(&state.pool)
                    .await
                    .map_err(|_| ApiError::internal("failed to mark payment capturing"))?;

                    let Some(psp_id) = psp_payment_id else {
                        sqlx::query(
                            "UPDATE payments SET state = 'FAILED', updated_at = clock_timestamp()
                             WHERE id = $1",
                        )
                        .bind(payment_id)
                        .execute(&state.pool)
                        .await
                        .map_err(|_| ApiError::internal("failed to fail missing psp id"))?;
                        seat_results.push(SeatCaptureResult {
                            seat_id: seat_id.to_string(),
                            authorized_amount: auth_money,
                            outcome: CaptureOutcome::Failed,
                        });
                        continue;
                    };

                    let cap_res = state
                        .psp
                        .capture(CaptureRequest {
                            psp_payment_id: psp_id,
                            amount: final_unit_price.clone(),
                            idempotency_key: format!("capture:{payment_id}"),
                        })
                        .await;

                    match cap_res {
                        Ok(captured) => {
                            let cap_amt = captured
                                .captured_amount
                                .map(|m| m.amount)
                                .unwrap_or(final_unit_price.amount);
                            let mut tx = state.pool.begin().await.map_err(|_| {
                                ApiError::internal("failed to begin capture save tx")
                            })?;
                            sqlx::query(
                                "UPDATE payments
                                 SET state = 'CAPTURED', captured_amount = $2, updated_at = clock_timestamp()
                                 WHERE id = $1",
                            )
                            .bind(payment_id)
                            .bind(cap_amt)
                            .execute(&mut *tx)
                            .await
                            .map_err(|_| ApiError::internal("failed to save captured payment"))?;
                            sqlx::query("UPDATE orders SET final_amount = $2 WHERE id = $1")
                                .bind(order_id)
                                .bind(cap_amt)
                                .execute(&mut *tx)
                                .await
                                .map_err(|_| {
                                    ApiError::internal("failed to save order final_amount")
                                })?;
                            tx.commit().await.map_err(|_| {
                                ApiError::internal("failed to commit capture save tx")
                            })?;
                            CaptureOutcome::Captured
                        }
                        Err(PspError::Declined(_)) => {
                            sqlx::query(
                                "UPDATE payments SET state = 'FAILED', updated_at = clock_timestamp()
                                 WHERE id = $1",
                            )
                            .bind(payment_id)
                            .execute(&state.pool)
                            .await
                            .map_err(|_| ApiError::internal("failed to mark capture failed"))?;
                            CaptureOutcome::Failed
                        }
                        Err(_) => {
                            sqlx::query(
                                "UPDATE payments SET state = 'UNKNOWN', updated_at = clock_timestamp()
                                 WHERE id = $1",
                            )
                            .bind(payment_id)
                            .execute(&state.pool)
                            .await
                            .map_err(|_| ApiError::internal("failed to mark capture unknown"))?;
                            all_resolved = false;
                            continue;
                        }
                    }
                }
                _ => {
                    all_resolved = false;
                    continue;
                }
            };

            seat_results.push(SeatCaptureResult {
                seat_id: seat_id.to_string(),
                authorized_amount: auth_money,
                outcome,
            });
        }

        if !all_resolved {
            continue;
        }

        let min_u32 = u32::try_from(min_seats).unwrap_or(1);
        let decision = decide_partial_capture(min_u32, &schedule, &seat_results)
            .map_err(|e| ApiError::internal(format!("capture policy error: {e}")))?;

        let mut tx = state
            .pool
            .begin()
            .await
            .map_err(|_| ApiError::internal("failed to begin settle crate tx"))?;

        let locked_state: Option<String> = sqlx::query_scalar(
            "SELECT state FROM crates WHERE id = $1 AND state = 'CAPTURING' FOR UPDATE SKIP LOCKED",
        )
        .bind(crate_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(|_| ApiError::internal("failed to lock capturing crate"))?;

        if locked_state.is_none() {
            tx.commit()
                .await
                .map_err(|_| ApiError::internal("failed to commit skipped settle tx"))?;
            continue;
        }

        match decision {
            CaptureDecision::Complete {
                issued_seat_ids,
                dropped_seat_ids,
                ..
            } => {
                CrateState::Capturing
                    .transition(CrateEvent::CapturesResolved {
                        captured_seats: u32::try_from(issued_seat_ids.len()).unwrap_or(0),
                        min_seats: min_u32,
                    })
                    .map_err(|e| ApiError::internal(format!("invalid transition: {e}")))?;

                for dropped_str in &dropped_seat_ids {
                    let dropped_id = Uuid::parse_str(dropped_str)
                        .map_err(|_| ApiError::internal("invalid dropped seat id"))?;
                    sqlx::query(
                        "UPDATE crate_seats
                         SET status = 'DROPPED', license_key_id = NULL, left_at = clock_timestamp()
                         WHERE id = $1",
                    )
                    .bind(dropped_id)
                    .execute(&mut *tx)
                    .await
                    .map_err(|_| ApiError::internal("failed to drop failed capture seat"))?;
                    release_reserved_key(
                        &mut tx,
                        dropped_id,
                        &format!("capture-fail:{dropped_id}"),
                    )
                    .await?;
                }

                for issued_str in &issued_seat_ids {
                    let issued_seat_id = Uuid::parse_str(issued_str)
                        .map_err(|_| ApiError::internal("invalid issued seat id"))?;
                    let order_id: Uuid =
                        sqlx::query_scalar("SELECT id FROM orders WHERE seat_id = $1")
                            .bind(issued_seat_id)
                            .fetch_one(&mut *tx)
                            .await
                            .map_err(|_| {
                                ApiError::internal("failed to load order for issued key")
                            })?;
                    issue_reserved_key(&mut tx, issued_seat_id, &format!("order:{order_id}"))
                        .await?;
                }

                sqlx::query(
                    "UPDATE crates SET state = 'COMPLETED', version = version + 1 WHERE id = $1",
                )
                .bind(crate_id)
                .execute(&mut *tx)
                .await
                .map_err(|_| ApiError::internal("failed to complete crate"))?;
                record_audit_event(
                    &mut tx,
                    None,
                    "crate",
                    &crate_id.to_string(),
                    "crate.completed",
                    serde_json::json!({
                        "state": "COMPLETED",
                        "issued_seats": issued_seat_ids.len(),
                        "dropped_seats": dropped_seat_ids.len(),
                    }),
                )
                .await?;
                notify_crate_updated(&mut tx, crate_id).await?;

                settled_ids.push(crate_id);
            }
            CaptureDecision::Unwind {
                refund_seat_ids,
                failed_seat_ids,
            } => {
                CrateState::Capturing
                    .transition(CrateEvent::CapturesResolved {
                        captured_seats: u32::try_from(refund_seat_ids.len()).unwrap_or(0),
                        min_seats: min_u32,
                    })
                    .map_err(|e| ApiError::internal(format!("invalid transition: {e}")))?;

                for failed_str in &failed_seat_ids {
                    let failed_id = Uuid::parse_str(failed_str)
                        .map_err(|_| ApiError::internal("invalid failed seat id"))?;
                    sqlx::query(
                        "UPDATE crate_seats
                         SET status = 'DROPPED', license_key_id = NULL, left_at = clock_timestamp()
                         WHERE id = $1",
                    )
                    .bind(failed_id)
                    .execute(&mut *tx)
                    .await
                    .map_err(|_| ApiError::internal("failed to drop failed seat"))?;
                    release_reserved_key(&mut tx, failed_id, &format!("unwind-fail:{failed_id}"))
                        .await?;
                }

                for refund_str in &refund_seat_ids {
                    let refund_seat_id = Uuid::parse_str(refund_str)
                        .map_err(|_| ApiError::internal("invalid refund seat id"))?;
                    sqlx::query(
                        "UPDATE payments p
                         SET state = 'REFUNDING', updated_at = clock_timestamp()
                         FROM orders o
                         WHERE o.id = p.order_id AND o.seat_id = $1 AND p.state = 'CAPTURED'",
                    )
                    .bind(refund_seat_id)
                    .execute(&mut *tx)
                    .await
                    .map_err(|_| ApiError::internal("failed to mark payment refunding"))?;
                }

                sqlx::query(
                    "UPDATE crates SET state = 'UNWINDING', version = version + 1 WHERE id = $1",
                )
                .bind(crate_id)
                .execute(&mut *tx)
                .await
                .map_err(|_| ApiError::internal("failed to mark crate unwinding"))?;
                record_audit_event(
                    &mut tx,
                    None,
                    "crate",
                    &crate_id.to_string(),
                    "crate.unwinding",
                    serde_json::json!({
                        "state": "UNWINDING",
                        "refund_seats": refund_seat_ids.len(),
                        "failed_seats": failed_seat_ids.len(),
                    }),
                )
                .await?;
                notify_crate_updated(&mut tx, crate_id).await?;
            }
        }

        tx.commit()
            .await
            .map_err(|_| ApiError::internal("failed to commit settle crate tx"))?;
    }

    Ok(settled_ids)
}

pub async fn unwind_failed_crates(state: &AppState) -> Result<Vec<Uuid>, ApiError> {
    let unwinding_ids: Vec<Uuid> = sqlx::query_scalar(
        "SELECT id FROM crates WHERE demo_id IS NULL AND state = 'UNWINDING' ORDER BY id ASC LIMIT 50",
    )
    .fetch_all(&state.pool)
    .await
    .map_err(|_| ApiError::internal("failed to query unwinding crates"))?;

    let mut failed_crate_ids = Vec::new();

    for crate_id in unwinding_ids {
        let seat_rows = sqlx::query(
            "SELECT cs.id AS seat_id, p.id AS payment_id, p.psp_payment_id,
                    COALESCE(p.captured_amount, p.authorized_amount) AS refund_amount,
                    trim(p.currency) AS currency
             FROM crate_seats cs
             JOIN orders o ON o.seat_id = cs.id
             JOIN payments p ON p.order_id = o.id
             WHERE cs.crate_id = $1
               AND cs.status = 'ACTIVE'
               AND p.state IN ('REFUNDING', 'CAPTURED', 'UNKNOWN')
             ORDER BY cs.joined_at ASC, cs.id ASC",
        )
        .bind(crate_id)
        .fetch_all(&state.pool)
        .await
        .map_err(|_| ApiError::internal("failed to load seats for unwind"))?;

        let mut any_pending = false;

        for srow in seat_rows {
            let seat_id: Uuid = srow
                .try_get("seat_id")
                .map_err(|_| ApiError::internal("invalid seat row"))?;
            let payment_id: Uuid = srow
                .try_get("payment_id")
                .map_err(|_| ApiError::internal("invalid seat row"))?;
            let psp_payment_id: Option<String> = srow
                .try_get("psp_payment_id")
                .map_err(|_| ApiError::internal("invalid seat row"))?;
            let refund_amount: i64 = srow
                .try_get("refund_amount")
                .map_err(|_| ApiError::internal("invalid seat row"))?;
            let currency: String = srow
                .try_get("currency")
                .map_err(|_| ApiError::internal("invalid seat row"))?;

            let Some(psp_id) = psp_payment_id else {
                any_pending = true;
                continue;
            };

            let money = Money::try_new(refund_amount, &currency)
                .map_err(|e| ApiError::internal(format!("invalid refund money: {e}")))?;

            let refund_res = state
                .psp
                .refund(RefundRequest {
                    psp_payment_id: psp_id,
                    amount: money,
                    idempotency_key: format!("refund:{payment_id}"),
                })
                .await;

            match refund_res {
                Ok(_) => {
                    let mut tx = state
                        .pool
                        .begin()
                        .await
                        .map_err(|_| ApiError::internal("failed to begin refund save tx"))?;

                    sqlx::query(
                        "UPDATE payments SET state = 'REFUNDED', updated_at = clock_timestamp()
                         WHERE id = $1",
                    )
                    .bind(payment_id)
                    .execute(&mut *tx)
                    .await
                    .map_err(|_| ApiError::internal("failed to mark payment refunded"))?;

                    sqlx::query(
                        "UPDATE crate_seats
                         SET status = 'DROPPED', license_key_id = NULL, left_at = clock_timestamp()
                         WHERE id = $1",
                    )
                    .bind(seat_id)
                    .execute(&mut *tx)
                    .await
                    .map_err(|_| ApiError::internal("failed to drop refunded seat"))?;

                    release_reserved_key(&mut tx, seat_id, &format!("refund:{payment_id}")).await?;

                    tx.commit()
                        .await
                        .map_err(|_| ApiError::internal("failed to commit refund save tx"))?;
                }
                Err(_) => {
                    // Keep payment in REFUNDING so the next worker tick retries.
                    any_pending = true;
                }
            }
        }

        if any_pending {
            continue;
        }

        let mut tx = state
            .pool
            .begin()
            .await
            .map_err(|_| ApiError::internal("failed to begin finalize unwind tx"))?;

        let locked_state: Option<String> = sqlx::query_scalar(
            "SELECT state FROM crates WHERE id = $1 AND state = 'UNWINDING' FOR UPDATE SKIP LOCKED",
        )
        .bind(crate_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(|_| ApiError::internal("failed to lock unwinding crate"))?;

        if locked_state.is_some() {
            let remaining: i64 = sqlx::query_scalar(
                "SELECT COUNT(*)::bigint
                 FROM crate_seats cs
                 JOIN orders o ON o.seat_id = cs.id
                 JOIN payments p ON p.order_id = o.id
                 WHERE cs.crate_id = $1 AND cs.status = 'ACTIVE'
                   AND p.state IN ('REFUNDING', 'CAPTURED', 'UNKNOWN')",
            )
            .bind(crate_id)
            .fetch_one(&mut *tx)
            .await
            .map_err(|_| ApiError::internal("failed to check remaining refunds"))?;

            if remaining == 0 {
                CrateState::Unwinding
                    .transition(CrateEvent::UnwindCompleted)
                    .map_err(|e| ApiError::internal(format!("invalid transition: {e}")))?;

                sqlx::query(
                    "UPDATE crates SET state = 'FAILED', version = version + 1 WHERE id = $1",
                )
                .bind(crate_id)
                .execute(&mut *tx)
                .await
                .map_err(|_| ApiError::internal("failed to mark crate failed"))?;
                record_audit_event(
                    &mut tx,
                    None,
                    "crate",
                    &crate_id.to_string(),
                    "crate.failed",
                    serde_json::json!({ "state": "FAILED" }),
                )
                .await?;
                notify_crate_updated(&mut tx, crate_id).await?;

                failed_crate_ids.push(crate_id);
            }
        }

        tx.commit()
            .await
            .map_err(|_| ApiError::internal("failed to commit finalize unwind tx"))?;
    }

    Ok(failed_crate_ids)
}

pub async fn void_late_authorizations(state: &AppState) -> Result<u64, ApiError> {
    let mut tx = state
        .pool
        .begin()
        .await
        .map_err(|_| ApiError::internal("failed to begin late auth void tx"))?;

    let rows = sqlx::query(
        "SELECT p.id AS payment_id, p.psp_payment_id, cs.id AS seat_id, cs.status AS seat_status
         FROM payments p
         JOIN orders o ON o.id = p.order_id
         JOIN crate_seats cs ON cs.id = o.seat_id
         JOIN crates c ON c.id = cs.crate_id
         WHERE p.demo_id IS NULL
           AND p.state = 'AUTHORIZED'
           AND p.psp_payment_id IS NOT NULL
           AND (
               cs.status IN ('DROPPED', 'LEFT')
               OR c.state IN ('EXPIRED', 'CANCELLED', 'FAILED')
           )
         FOR UPDATE OF p SKIP LOCKED",
    )
    .fetch_all(&mut *tx)
    .await
    .map_err(|_| ApiError::internal("failed to query late authorizations"))?;

    let mut to_void = Vec::with_capacity(rows.len());
    for row in rows {
        let payment_id: Uuid = row
            .try_get("payment_id")
            .map_err(|_| ApiError::internal("invalid late auth row"))?;
        let psp_payment_id: String = row
            .try_get("psp_payment_id")
            .map_err(|_| ApiError::internal("invalid late auth row"))?;
        let seat_id: Uuid = row
            .try_get("seat_id")
            .map_err(|_| ApiError::internal("invalid late auth row"))?;
        let seat_status: String = row
            .try_get("seat_status")
            .map_err(|_| ApiError::internal("invalid late auth row"))?;

        if seat_status == "ACTIVE" {
            sqlx::query(
                "UPDATE crate_seats
                 SET status = 'DROPPED', license_key_id = NULL, left_at = clock_timestamp()
                 WHERE id = $1",
            )
            .bind(seat_id)
            .execute(&mut *tx)
            .await
            .map_err(|_| ApiError::internal("failed to drop late seat"))?;

            release_reserved_key(&mut tx, seat_id, &format!("late-auth:{payment_id}")).await?;
        }

        sqlx::query(
            "UPDATE payments SET state = 'VOIDING', updated_at = clock_timestamp() WHERE id = $1",
        )
        .bind(payment_id)
        .execute(&mut *tx)
        .await
        .map_err(|_| ApiError::internal("failed to mark late auth voiding"))?;

        to_void.push((payment_id, psp_payment_id));
    }

    tx.commit()
        .await
        .map_err(|_| ApiError::internal("failed to commit late auth void prep"))?;

    let mut voided = 0u64;
    for (pid, psp_id) in to_void {
        let res = state
            .psp
            .void(VoidRequest {
                psp_payment_id: psp_id,
                idempotency_key: format!("void:{pid}"),
            })
            .await;
        let next = if res.is_ok() {
            voided += 1;
            "VOIDED"
        } else {
            "UNKNOWN"
        };
        sqlx::query("UPDATE payments SET state = $2, updated_at = clock_timestamp() WHERE id = $1")
            .bind(pid)
            .bind(next)
            .execute(&state.pool)
            .await
            .map_err(|_| ApiError::internal("failed to finalize late auth void"))?;
    }

    Ok(voided)
}

pub async fn run_deadline_and_capture_tick(state: &AppState) -> Result<(), ApiError> {
    lock_filled_and_due_crates(&state.pool).await?;
    expire_unfilled_crates(state).await?;
    capture_locked_crates(state).await?;
    unwind_failed_crates(state).await?;
    void_late_authorizations(state).await?;
    Ok(())
}
