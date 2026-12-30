pub mod outbox;
pub mod reconcile;
pub mod webhooks;

use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use rand::Rng;
use serde::{Deserialize, Serialize};
use sqlx::{PgPool, Row};
use uuid::Uuid;

use crate::auth::guards::require_order_owner;
use crate::auth::AuthUser;
use crate::catalog::{MoneyDto, PageInfoDto};
use crate::error::ApiError;
use crate::idempotency::{
    begin_idempotent, complete_idempotent, hash_request_body, require_idempotency_key,
    IdempotencyOutcome,
};
use crate::inventory::reservation::reserve_available_key;
use crate::state::AppState;

use self::outbox::{process_outbox_job, SoloSettlePayload};

const CROCKFORD_ALPHABET: &[u8] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

#[derive(Debug, Deserialize)]
pub struct SoloCheckoutRequest {
    pub product_id: Uuid,
    pub payment_method_token: String,
}

#[derive(Debug, Deserialize)]
pub struct OrdersQuery {
    pub cursor: Option<String>,
    pub limit: Option<i64>,
}

#[derive(Debug, Serialize)]
pub struct OrderSummaryDto {
    pub id: Uuid,
    pub crate_id: Uuid,
    pub seat_id: Uuid,
    pub user_id: Uuid,
    pub product_name: String,
    pub authorized_amount: MoneyDto,
    pub final_amount: Option<MoneyDto>,
    pub payment_state: String,
    pub created_at: String,
}

#[derive(Debug, Serialize)]
pub struct OrderPageDto {
    pub items: Vec<OrderSummaryDto>,
    pub page: PageInfoDto,
}

pub fn generate_crate_code() -> String {
    let mut rng = rand::thread_rng();
    (0..6)
        .map(|_| {
            let idx = rng.gen_range(0..CROCKFORD_ALPHABET.len());
            CROCKFORD_ALPHABET[idx] as char
        })
        .collect()
}

pub async fn load_order_summary(
    pool: &PgPool,
    order_id: Uuid,
) -> Result<OrderSummaryDto, ApiError> {
    let row = sqlx::query(
        "SELECT o.id, o.crate_id, o.seat_id, o.user_id, pr.name AS product_name,
                o.authorized_amount, o.final_amount, trim(o.currency) AS currency,
                p.state AS payment_state,
                to_char(o.created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS created_at
         FROM orders o
         JOIN crates c ON c.id = o.crate_id
         JOIN products pr ON pr.id = c.product_id
         JOIN payments p ON p.order_id = o.id
         WHERE o.id = $1",
    )
    .bind(order_id)
    .fetch_optional(pool)
    .await
    .map_err(|_| ApiError::internal("failed to load order"))?;

    let Some(row) = row else {
        return Err(ApiError::not_found("ORDER_NOT_FOUND", "Order not found."));
    };

    let currency: String = row
        .try_get("currency")
        .map_err(|_| ApiError::internal("invalid order row"))?;
    let authorized_amount: i64 = row
        .try_get("authorized_amount")
        .map_err(|_| ApiError::internal("invalid order row"))?;
    let final_amount: Option<i64> = row
        .try_get("final_amount")
        .map_err(|_| ApiError::internal("invalid order row"))?;

    Ok(OrderSummaryDto {
        id: row
            .try_get("id")
            .map_err(|_| ApiError::internal("invalid order row"))?,
        crate_id: row
            .try_get("crate_id")
            .map_err(|_| ApiError::internal("invalid order row"))?,
        seat_id: row
            .try_get("seat_id")
            .map_err(|_| ApiError::internal("invalid order row"))?,
        user_id: row
            .try_get("user_id")
            .map_err(|_| ApiError::internal("invalid order row"))?,
        product_name: row
            .try_get("product_name")
            .map_err(|_| ApiError::internal("invalid order row"))?,
        authorized_amount: MoneyDto {
            amount: authorized_amount,
            currency: currency.clone(),
        },
        final_amount: final_amount.map(|amount| MoneyDto { amount, currency }),
        payment_state: row
            .try_get("payment_state")
            .map_err(|_| ApiError::internal("invalid order row"))?,
        created_at: row
            .try_get("created_at")
            .map_err(|_| ApiError::internal("invalid order row"))?,
    })
}

pub async fn solo_checkout(
    State(state): State<AppState>,
    auth_user: AuthUser,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, ApiError> {
    let idem_key = require_idempotency_key(&headers)?;
    let req: SoloCheckoutRequest = serde_json::from_slice(&body).map_err(|_| {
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

    let product_row = sqlx::query(
        "SELECT state, active_price_version_id
         FROM products
         WHERE id = $1 AND demo_id IS NULL",
    )
    .bind(req.product_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|_| ApiError::internal("failed to load product"))?;

    let Some(product_row) = product_row else {
        return Err(ApiError::not_found(
            "PRODUCT_NOT_FOUND",
            "Product not found.",
        ));
    };
    let product_state: String = product_row
        .try_get("state")
        .map_err(|_| ApiError::internal("invalid product row"))?;
    let active_pv_id: Option<Uuid> = product_row
        .try_get("active_price_version_id")
        .map_err(|_| ApiError::internal("invalid product row"))?;

    if product_state != "published" {
        return Err(ApiError::unprocessable(
            "PRODUCT_NOT_PUBLISHED",
            "Product is not published.",
            vec![],
        ));
    }
    let Some(price_version_id) = active_pv_id else {
        return Err(ApiError::unprocessable(
            "MISSING_PRICE_VERSION",
            "Product has no active price version.",
            vec![],
        ));
    };

    let tier_row = sqlx::query(
        "SELECT unit_price_amount, trim(currency) AS currency
         FROM price_tiers
         WHERE price_version_id = $1 AND min_qty <= 1
         ORDER BY min_qty DESC
         LIMIT 1",
    )
    .bind(price_version_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|_| ApiError::internal("failed to load unit price"))?;

    let Some(tier_row) = tier_row else {
        return Err(ApiError::unprocessable(
            "SOLO_TIER_UNAVAILABLE",
            "Product does not have a single-seat price tier.",
            vec![],
        ));
    };
    let unit_price: i64 = tier_row
        .try_get("unit_price_amount")
        .map_err(|_| ApiError::internal("invalid tier row"))?;
    let currency: String = tier_row
        .try_get("currency")
        .map_err(|_| ApiError::internal("invalid tier row"))?;

    let crate_id = Uuid::new_v4();
    let seat_id = Uuid::new_v4();
    let order_id = Uuid::new_v4();
    let payment_id = Uuid::new_v4();
    let code = generate_crate_code();

    sqlx::query(
        "INSERT INTO crates (id, demo_id, code, product_id, price_version_id, host_id, min_seats, max_seats, state, expires_at)
         VALUES ($1, NULL, $2, $3, $4, $5, 1, 1, 'OPEN', clock_timestamp() + INTERVAL '1 hour')",
    )
    .bind(crate_id)
    .bind(&code)
    .bind(req.product_id)
    .bind(price_version_id)
    .bind(auth_user.id)
    .execute(&mut *tx)
    .await
    .map_err(|_| ApiError::internal("failed to create solo crate"))?;

    sqlx::query(
        "INSERT INTO crate_seats (id, demo_id, crate_id, user_id, status)
         VALUES ($1, NULL, $2, $3, 'ACTIVE')",
    )
    .bind(seat_id)
    .bind(crate_id)
    .bind(auth_user.id)
    .execute(&mut *tx)
    .await
    .map_err(|_| ApiError::internal("failed to create seat"))?;

    let key_id =
        reserve_available_key(&mut tx, req.product_id, seat_id, &format!("seat:{seat_id}")).await?;

    sqlx::query("UPDATE crate_seats SET license_key_id = $2 WHERE id = $1")
        .bind(seat_id)
        .bind(key_id)
        .execute(&mut *tx)
        .await
        .map_err(|_| ApiError::internal("failed to link reserved key"))?;

    sqlx::query(
        "INSERT INTO orders (id, demo_id, crate_id, seat_id, user_id, authorized_amount, currency)
         VALUES ($1, NULL, $2, $3, $4, $5, $6)",
    )
    .bind(order_id)
    .bind(crate_id)
    .bind(seat_id)
    .bind(auth_user.id)
    .bind(unit_price)
    .bind(&currency)
    .execute(&mut *tx)
    .await
    .map_err(|_| ApiError::internal("failed to create order"))?;

    sqlx::query(
        "INSERT INTO payments (id, demo_id, order_id, state, authorized_amount, currency, outbound_idempotency_key)
         VALUES ($1, NULL, $2, 'AUTHORIZING', $3, $4, $5)",
    )
    .bind(payment_id)
    .bind(order_id)
    .bind(unit_price)
    .bind(&currency)
    .bind(format!("authorize:{payment_id}"))
    .execute(&mut *tx)
    .await
    .map_err(|_| ApiError::internal("failed to create payment"))?;

    let outbox_payload = serde_json::to_value(SoloSettlePayload {
        payment_id,
        order_id,
        seat_id,
        crate_id,
        payment_method_token: req.payment_method_token,
        amount: unit_price,
        currency,
    })
    .map_err(|_| ApiError::internal("failed to serialize outbox payload"))?;

    let outbox_id: i64 = sqlx::query_scalar(
        "INSERT INTO outbox (demo_id, topic, payload, state)
         VALUES (NULL, 'checkout.solo.settle', $1, 'PENDING')
         RETURNING id",
    )
    .bind(&outbox_payload)
    .fetch_one(&mut *tx)
    .await
    .map_err(|_| ApiError::internal("failed to enqueue outbox job"))?;

    tx.commit()
        .await
        .map_err(|_| ApiError::internal("failed to commit solo checkout"))?;

    // Process outbox outside the transaction so no external PSP call runs inside a DB tx.
    process_outbox_job(&state, outbox_id).await?;

    let summary = load_order_summary(&state.pool, order_id).await?;

    // Persist final idempotency response after settlement.
    let mut complete_tx = state
        .pool
        .begin()
        .await
        .map_err(|_| ApiError::internal("failed to begin idempotency completion tx"))?;
    complete_idempotent(
        &mut complete_tx,
        auth_user.id,
        &idem_key,
        StatusCode::CREATED,
        &summary,
    )
    .await?;
    complete_tx
        .commit()
        .await
        .map_err(|_| ApiError::internal("failed to commit idempotency completion"))?;

    Ok((StatusCode::CREATED, Json(summary)).into_response())
}

pub async fn list_orders(
    State(state): State<AppState>,
    auth_user: AuthUser,
    Query(query): Query<OrdersQuery>,
) -> Result<Json<OrderPageDto>, ApiError> {
    let limit = query.limit.unwrap_or(20).clamp(1, 100);
    let cursor_id = query
        .cursor
        .as_deref()
        .map(Uuid::parse_str)
        .transpose()
        .map_err(|_| ApiError::bad_request("INVALID_CURSOR", "Invalid order cursor."))?;

    let order_ids: Vec<Uuid> = sqlx::query_scalar(
        "SELECT id
         FROM orders
         WHERE user_id = $1 AND demo_id IS NULL
           AND ($2::uuid IS NULL OR id > $2)
         ORDER BY id ASC
         LIMIT $3",
    )
    .bind(auth_user.id)
    .bind(cursor_id)
    .bind(limit + 1)
    .fetch_all(&state.pool)
    .await
    .map_err(|_| ApiError::internal("failed to list orders"))?;

    let has_more = order_ids.len() as i64 > limit;
    let mut items = Vec::new();
    for oid in order_ids.into_iter().take(limit as usize) {
        items.push(load_order_summary(&state.pool, oid).await?);
    }
    let next_cursor = if has_more {
        items.last().map(|o| o.id.to_string())
    } else {
        None
    };

    Ok(Json(OrderPageDto {
        items,
        page: PageInfoDto {
            next_cursor,
            has_more,
        },
    }))
}

pub async fn get_order(
    State(state): State<AppState>,
    auth_user: AuthUser,
    Path(order_id): Path<Uuid>,
) -> Result<Json<OrderSummaryDto>, ApiError> {
    let exists: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM orders WHERE id = $1 AND demo_id IS NULL)")
            .bind(order_id)
            .fetch_one(&state.pool)
            .await
            .map_err(|_| ApiError::internal("failed to query order"))?;
    if !exists {
        return Err(ApiError::not_found("ORDER_NOT_FOUND", "Order not found."));
    }

    require_order_owner(&state.pool, order_id, auth_user.id).await?;
    let summary = load_order_summary(&state.pool, order_id).await?;
    Ok(Json(summary))
}
