use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use sqlx::{PgConnection, Row};
use uuid::Uuid;

use crate::auth::AuthUser;
use crate::error::ApiError;
use crate::idempotency::{
    begin_idempotent, complete_idempotent, hash_request_body, require_idempotency_key,
    IdempotencyOutcome,
};
use crate::inventory::reservation::reserve_available_key;
use crate::state::AppState;

use super::dto::{CrateSeatDto, JoinCrateRequest, JoinCrateResponseDto};
use super::{build_price_schedule, load_crate_seats, load_crate_summary, load_crate_tiers};

pub(crate) struct ClaimedSeat {
    pub seat_id: Uuid,
    pub order_id: Uuid,
    pub payment_id: Uuid,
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
    let mut tx = state
        .pool
        .begin()
        .await
        .map_err(|_| ApiError::internal("failed to begin transaction"))?;

    if let IdempotencyOutcome::Replay { status, body } =
        begin_idempotent(&mut tx, auth_user.id, &idem_key, &request_hash).await?
    {
        return Ok((status, Json(body)).into_response());
    }

    let claimed = claim_seat_tx(&mut tx, crate_id, auth_user.id).await?;
    let response_dto = load_join_response(
        &mut tx,
        crate_id,
        claimed.seat_id,
        claimed.order_id,
        claimed.payment_id,
    )
    .await?;

    let payload = complete_idempotent(
        &mut tx,
        auth_user.id,
        &idem_key,
        StatusCode::CREATED,
        &response_dto,
    )
    .await?;

    tx.commit()
        .await
        .map_err(|_| ApiError::internal("failed to commit seat claim"))?;

    Ok((StatusCode::CREATED, Json(payload)).into_response())
}
