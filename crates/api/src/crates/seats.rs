use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use domain::crate_sm::IN_FLIGHT_GRACE_SECONDS;
use domain::{CrateEvent, CrateState, Money};
use psp::{AuthorizeRequest, PspError, VoidRequest};
use sqlx::{PgConnection, Row};
use uuid::Uuid;

use crate::auth::AuthUser;
use crate::error::ApiError;
use crate::idempotency::{
    begin_idempotent, complete_idempotent, hash_request_body, require_idempotency_key,
    IdempotencyOutcome,
};
use crate::inventory::reservation::{release_reserved_key, reserve_available_key};
use crate::state::AppState;

use super::dto::{CrateSeatDto, JoinCrateRequest, JoinCrateResponseDto};
use super::{build_price_schedule, load_crate_seats, load_crate_summary, load_crate_tiers};

pub(crate) struct ClaimedSeat {
    pub seat_id: Uuid,
    pub order_id: Uuid,
    pub payment_id: Uuid,
    pub authorized_amount: i64,
    pub currency: String,
    pub outbound_idempotency_key: String,
}

pub(crate) async fn claim_seat_tx(
    conn: &mut PgConnection,
    crate_id: Uuid,
    user_id: Uuid,
) -> Result<ClaimedSeat, ApiError> {
    let crate_row = sqlx::query(
        "SELECT id, product_id, price_version_id, min_seats, max_seats, state,
                expires_at <= clock_timestamp() AS is_expired
         FROM crates
         WHERE id = $1 AND demo_id IS NULL
         FOR UPDATE",
    )
    .bind(crate_id)
    .fetch_optional(&mut *conn)
    .await
    .map_err(|_| ApiError::internal("failed to lock crate"))?;

    let Some(crate_row) = crate_row else {
        return Err(ApiError::not_found("CRATE_NOT_FOUND", "Crate not found."));
    };

    let state: String = crate_row
        .try_get("state")
        .map_err(|_| ApiError::internal("invalid crate row"))?;
    let is_expired: bool = crate_row
        .try_get("is_expired")
        .map_err(|_| ApiError::internal("invalid crate row"))?;
    if state != "OPEN" {
        return Err(ApiError::conflict(
            "CRATE_NOT_OPEN",
            "Crate is not open for joining.",
        ));
    }
    if is_expired {
        return Err(ApiError::conflict(
            "CRATE_EXPIRED",
            "Crate deadline has passed.",
        ));
    }

    let existing_seat: Option<Uuid> = sqlx::query_scalar(
        "SELECT id FROM crate_seats
         WHERE crate_id = $1 AND user_id = $2 AND status = 'ACTIVE'",
    )
    .bind(crate_id)
    .bind(user_id)
    .fetch_optional(&mut *conn)
    .await
    .map_err(|_| ApiError::internal("failed to check existing seat"))?;
    if existing_seat.is_some() {
        return Err(ApiError::conflict(
            "ALREADY_JOINED",
            "You already have an active seat in this crate.",
        ));
    }

    let max_seats: i32 = crate_row
        .try_get("max_seats")
        .map_err(|_| ApiError::internal("invalid crate row"))?;
    let active_seats: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint FROM crate_seats
         WHERE crate_id = $1 AND status = 'ACTIVE'",
    )
    .bind(crate_id)
    .fetch_one(&mut *conn)
    .await
    .map_err(|_| ApiError::internal("failed to count active seats"))?;

    if active_seats >= i64::from(max_seats) {
        return Err(ApiError::conflict(
            "CRATE_FULL",
            "Crate has reached its maximum seat capacity.",
        ));
    }

    let product_id: Uuid = crate_row
        .try_get("product_id")
        .map_err(|_| ApiError::internal("invalid crate row"))?;
    let price_version_id: Uuid = crate_row
        .try_get("price_version_id")
        .map_err(|_| ApiError::internal("invalid crate row"))?;
    let min_seats: i32 = crate_row
        .try_get("min_seats")
        .map_err(|_| ApiError::internal("invalid crate row"))?;

    let tiers = load_crate_tiers(conn, price_version_id).await?;
    let schedule = build_price_schedule(&tiers)?;
    let min_seats_u32 = u32::try_from(min_seats).unwrap_or(1);
    let promised_price = schedule
        .price_for_seats(min_seats_u32)
        .map_err(|e| ApiError::internal(format!("failed to compute promised price: {e}")))?;

    let seat_id = Uuid::new_v4();
    let order_id = Uuid::new_v4();
    let payment_id = Uuid::new_v4();
    let currency = promised_price.currency.to_string();
    let outbound_idempotency_key = format!("authorize:{payment_id}");

    sqlx::query(
        "INSERT INTO crate_seats (id, demo_id, crate_id, user_id, status)
         VALUES ($1, NULL, $2, $3, 'ACTIVE')",
    )
    .bind(seat_id)
    .bind(crate_id)
    .bind(user_id)
    .execute(&mut *conn)
    .await
    .map_err(|_| ApiError::internal("failed to create seat"))?;

    let key_id =
        reserve_available_key(conn, product_id, seat_id, &format!("seat:{seat_id}")).await?;

    sqlx::query("UPDATE crate_seats SET license_key_id = $2 WHERE id = $1")
        .bind(seat_id)
        .bind(key_id)
        .execute(&mut *conn)
        .await
        .map_err(|_| ApiError::internal("failed to link reserved key"))?;

    sqlx::query(
        "INSERT INTO orders (id, demo_id, crate_id, seat_id, user_id, authorized_amount, currency)
         VALUES ($1, NULL, $2, $3, $4, $5, $6)",
    )
    .bind(order_id)
    .bind(crate_id)
    .bind(seat_id)
    .bind(user_id)
    .bind(promised_price.amount)
    .bind(&currency)
    .execute(&mut *conn)
    .await
    .map_err(|_| ApiError::internal("failed to create order"))?;

    sqlx::query(
        "INSERT INTO payments (
            id, demo_id, order_id, state, authorized_amount, currency, outbound_idempotency_key
         )
         VALUES ($1, NULL, $2, 'AUTHORIZING', $3, $4, $5)",
    )
    .bind(payment_id)
    .bind(order_id)
    .bind(promised_price.amount)
    .bind(&currency)
    .bind(&outbound_idempotency_key)
    .execute(&mut *conn)
    .await
    .map_err(|_| ApiError::internal("failed to create payment"))?;

    sqlx::query("UPDATE crates SET version = version + 1 WHERE id = $1")
        .bind(crate_id)
        .execute(&mut *conn)
        .await
        .map_err(|_| ApiError::internal("failed to bump crate version"))?;

    Ok(ClaimedSeat {
        seat_id,
        order_id,
        payment_id,
        authorized_amount: promised_price.amount,
        currency,
        outbound_idempotency_key,
    })
}

pub(crate) async fn load_join_response(
    conn: &mut PgConnection,
    crate_id: Uuid,
    seat_id: Uuid,
    order_id: Uuid,
    payment_id: Uuid,
) -> Result<JoinCrateResponseDto, ApiError> {
    let crate_summary = load_crate_summary(conn, crate_id).await?;
    let seats = load_crate_seats(conn, crate_id).await?;
    let seat: CrateSeatDto = seats
        .into_iter()
        .find(|s| s.id == seat_id)
        .ok_or_else(|| ApiError::internal("claimed seat missing"))?;

    Ok(JoinCrateResponseDto {
        crate_summary,
        seat,
        order_id,
        payment_id,
    })
}

async fn clear_in_progress_idempotency(
    conn: &mut PgConnection,
    user_id: Uuid,
    idem_key: &str,
) -> Result<(), ApiError> {
    sqlx::query(
        "DELETE FROM idempotency_keys
         WHERE user_id = $1 AND idempotency_key = $2 AND state = 'IN_PROGRESS'",
    )
    .bind(user_id)
    .bind(idem_key)
    .execute(&mut *conn)
    .await
    .map_err(|_| ApiError::internal("failed to clear idempotency key"))?;
    Ok(())
}

async fn handle_failed_authorization(
    state: &AppState,
    crate_id: Uuid,
    claimed: &ClaimedSeat,
    user_id: Uuid,
    idem_key: &str,
    mark_unknown: bool,
) -> Result<(), ApiError> {
    let mut tx = state
        .pool
        .begin()
        .await
        .map_err(|_| ApiError::internal("failed to begin auth failure tx"))?;

    if mark_unknown {
        sqlx::query(
            "UPDATE payments SET state = 'UNKNOWN', updated_at = clock_timestamp()
             WHERE id = $1",
        )
        .bind(claimed.payment_id)
        .execute(&mut *tx)
        .await
        .map_err(|_| ApiError::internal("failed to mark payment unknown"))?;
    } else {
        sqlx::query("SELECT id FROM crates WHERE id = $1 FOR UPDATE")
            .bind(crate_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(|_| ApiError::internal("failed to lock crate"))?;

        sqlx::query(
            "UPDATE payments SET state = 'FAILED', updated_at = clock_timestamp()
             WHERE id = $1",
        )
        .bind(claimed.payment_id)
        .execute(&mut *tx)
        .await
        .map_err(|_| ApiError::internal("failed to mark payment failed"))?;

        release_reserved_key(
            &mut tx,
            claimed.seat_id,
            &format!("fail:{}", claimed.payment_id),
        )
        .await?;

        sqlx::query(
            "UPDATE crate_seats
             SET status = 'DROPPED', license_key_id = NULL, left_at = clock_timestamp()
             WHERE id = $1 AND status = 'ACTIVE'",
        )
        .bind(claimed.seat_id)
        .execute(&mut *tx)
        .await
        .map_err(|_| ApiError::internal("failed to drop seat"))?;

        sqlx::query("UPDATE crates SET version = version + 1 WHERE id = $1")
            .bind(crate_id)
            .execute(&mut *tx)
            .await
            .map_err(|_| ApiError::internal("failed to bump crate version"))?;
    }

    clear_in_progress_idempotency(&mut tx, user_id, idem_key).await?;
    tx.commit()
        .await
        .map_err(|_| ApiError::internal("failed to commit auth failure tx"))?;
    Ok(())
}

pub async fn join_crate(
    State(state): State<AppState>,
    auth_user: AuthUser,
    Path(crate_id): Path<Uuid>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, ApiError> {
    let idem_key = require_idempotency_key(&headers)?;
    let req: JoinCrateRequest = serde_json::from_slice(&body).map_err(|_| {
        ApiError::unprocessable("INVALID_JSON", "Malformed JSON request body.", vec![])
    })?;
    if req.payment_method_token.trim().is_empty() {
        return Err(ApiError::unprocessable(
            "INVALID_PAYMENT_METHOD",
            "payment_method_token must not be empty.",
            vec![],
        ));
    }

    let request_hash = hash_request_body(&body);
    let mut tx1 = state
        .pool
        .begin()
        .await
        .map_err(|_| ApiError::internal("failed to begin transaction"))?;

    if let IdempotencyOutcome::Replay { status, body } =
        begin_idempotent(&mut tx1, auth_user.id, &idem_key, &request_hash).await?
    {
        return Ok((status, Json(body)).into_response());
    }

    let claimed = claim_seat_tx(&mut tx1, crate_id, auth_user.id).await?;
    tx1.commit()
        .await
        .map_err(|_| ApiError::internal("failed to commit seat claim"))?;

    // Authorize outside any open database transaction.
    let money = Money::try_new(claimed.authorized_amount, &claimed.currency)
        .map_err(|e| ApiError::internal(format!("invalid money amount: {e}")))?;
    let auth_res = state
        .psp
        .authorize(AuthorizeRequest {
            payment_method_token: req.payment_method_token,
            amount: money,
            idempotency_key: claimed.outbound_idempotency_key.clone(),
            hold_ttl_seconds: None,
        })
        .await;

    let provider_payment = match auth_res {
        Ok(pp) => pp,
        Err(PspError::Declined(reason)) => {
            handle_failed_authorization(&state, crate_id, &claimed, auth_user.id, &idem_key, false)
                .await?;
            return Err(ApiError::unprocessable(
                "PAYMENT_DECLINED",
                format!("Payment authorization was declined: {reason}"),
                vec![],
            ));
        }
        Err(_) => {
            handle_failed_authorization(&state, crate_id, &claimed, auth_user.id, &idem_key, true)
                .await?;
            return Err(ApiError::conflict(
                "PAYMENT_UNKNOWN",
                "Payment authorization outcome is unknown and will be reconciled.",
            ));
        }
    };

    let mut tx2 = state
        .pool
        .begin()
        .await
        .map_err(|_| ApiError::internal("failed to begin auth finalization tx"))?;

    let crate_row = sqlx::query(
        "SELECT state, max_seats,
                clock_timestamp() <= expires_at + ($2 * INTERVAL '1 second') AS within_grace
         FROM crates
         WHERE id = $1
         FOR UPDATE",
    )
    .bind(crate_id)
    .bind(i64::try_from(IN_FLIGHT_GRACE_SECONDS).unwrap_or(60))
    .fetch_one(&mut *tx2)
    .await
    .map_err(|_| ApiError::internal("failed to lock crate for finalization"))?;

    let crate_state_str: String = crate_row
        .try_get("state")
        .map_err(|_| ApiError::internal("invalid crate row"))?;
    let max_seats: i32 = crate_row
        .try_get("max_seats")
        .map_err(|_| ApiError::internal("invalid crate row"))?;
    let within_grace: bool = crate_row
        .try_get("within_grace")
        .map_err(|_| ApiError::internal("invalid crate row"))?;

    let seat_status: String = sqlx::query_scalar("SELECT status FROM crate_seats WHERE id = $1")
        .bind(claimed.seat_id)
        .fetch_one(&mut *tx2)
        .await
        .map_err(|_| ApiError::internal("failed to read seat status"))?;

    let can_accept = crate_state_str == "OPEN" && within_grace && seat_status == "ACTIVE";

    if !can_accept {
        if seat_status == "ACTIVE" {
            release_reserved_key(
                &mut tx2,
                claimed.seat_id,
                &format!("late:{}", claimed.payment_id),
            )
            .await?;
            sqlx::query(
                "UPDATE crate_seats
                 SET status = 'DROPPED', license_key_id = NULL, left_at = clock_timestamp()
                 WHERE id = $1",
            )
            .bind(claimed.seat_id)
            .execute(&mut *tx2)
            .await
            .map_err(|_| ApiError::internal("failed to drop late seat"))?;
        }

        sqlx::query(
            "UPDATE payments
             SET state = 'VOIDING', psp_payment_id = $2, updated_at = clock_timestamp()
             WHERE id = $1",
        )
        .bind(claimed.payment_id)
        .bind(&provider_payment.psp_payment_id)
        .execute(&mut *tx2)
        .await
        .map_err(|_| ApiError::internal("failed to mark late payment voiding"))?;

        clear_in_progress_idempotency(&mut tx2, auth_user.id, &idem_key).await?;
        tx2.commit()
            .await
            .map_err(|_| ApiError::internal("failed to commit late void prep"))?;

        let void_res = state
            .psp
            .void(VoidRequest {
                psp_payment_id: provider_payment.psp_payment_id,
                idempotency_key: format!("void:{}", claimed.payment_id),
            })
            .await;

        let final_state = if void_res.is_ok() {
            "VOIDED"
        } else {
            "UNKNOWN"
        };
        sqlx::query("UPDATE payments SET state = $2, updated_at = clock_timestamp() WHERE id = $1")
            .bind(claimed.payment_id)
            .bind(final_state)
            .execute(&state.pool)
            .await
            .map_err(|_| ApiError::internal("failed to finalize late void"))?;

        return Err(ApiError::conflict(
            "CRATE_CLOSED",
            "Crate closed before authorization completed; payment hold voided.",
        ));
    }

    sqlx::query(
        "UPDATE payments
         SET state = 'AUTHORIZED', psp_payment_id = $2, updated_at = clock_timestamp()
         WHERE id = $1",
    )
    .bind(claimed.payment_id)
    .bind(&provider_payment.psp_payment_id)
    .execute(&mut *tx2)
    .await
    .map_err(|_| ApiError::internal("failed to mark payment authorized"))?;

    let authorized_seats: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint
         FROM crate_seats cs
         JOIN orders o ON o.seat_id = cs.id
         JOIN payments p ON p.order_id = o.id
         WHERE cs.crate_id = $1 AND cs.status = 'ACTIVE' AND p.state = 'AUTHORIZED'",
    )
    .bind(crate_id)
    .fetch_one(&mut *tx2)
    .await
    .map_err(|_| ApiError::internal("failed to count authorized seats"))?;

    let next_state = CrateState::Open
        .transition(CrateEvent::SeatAuthorized {
            authorized_seats: u32::try_from(authorized_seats).unwrap_or(0),
            max_seats: u32::try_from(max_seats).unwrap_or(1),
        })
        .map_err(|e| ApiError::internal(format!("invalid crate transition: {e}")))?;

    if next_state == CrateState::Locked {
        sqlx::query("UPDATE crates SET state = 'LOCKED', version = version + 1 WHERE id = $1")
            .bind(crate_id)
            .execute(&mut *tx2)
            .await
            .map_err(|_| ApiError::internal("failed to lock full crate"))?;
    } else {
        sqlx::query("UPDATE crates SET version = version + 1 WHERE id = $1")
            .bind(crate_id)
            .execute(&mut *tx2)
            .await
            .map_err(|_| ApiError::internal("failed to bump crate version"))?;
    }

    let response_dto = load_join_response(
        &mut tx2,
        crate_id,
        claimed.seat_id,
        claimed.order_id,
        claimed.payment_id,
    )
    .await?;

    let payload = complete_idempotent(
        &mut tx2,
        auth_user.id,
        &idem_key,
        StatusCode::CREATED,
        &response_dto,
    )
    .await?;

    tx2.commit()
        .await
        .map_err(|_| ApiError::internal("failed to commit seat authorization"))?;

    Ok((StatusCode::CREATED, Json(payload)).into_response())
}
