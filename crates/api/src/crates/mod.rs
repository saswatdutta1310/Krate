pub mod dto;
pub mod seats;
pub mod worker;

pub use crate::inventory::reservation::expire_stale_reservations as expire_abandoned_holds;

use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use domain::{CrateConfig, Money, PriceSchedule, PriceTier};
use sqlx::{PgConnection, Row};
use uuid::Uuid;

use crate::audit::record_audit_event_scoped;
use crate::auth::AuthUser;
use crate::catalog::{MoneyDto, PageInfoDto, PriceTierDto};
use crate::checkout::generate_crate_code;
use crate::error::ApiError;
use crate::idempotency::{
    begin_idempotent, complete_idempotent, hash_request_body, require_idempotency_key,
    IdempotencyOutcome,
};
use crate::realtime::notify_crate_updated;
use crate::state::AppState;

use self::dto::{
    CrateDetailDto, CratePageDto, CratePreviewDto, CrateSeatDto, CrateSummaryDto,
    CreateCrateRequest, ListCratesQuery,
};

fn is_valid_crockford_code(code: &str) -> bool {
    code.len() == 6
        && code
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'A'..=b'H' | b'J'..=b'K' | b'M'..=b'N' | b'P'..=b'T' | b'V'..=b'Z'))
}

pub(crate) async fn load_crate_tiers(
    conn: &mut PgConnection,
    price_version_id: Uuid,
) -> Result<Vec<PriceTierDto>, ApiError> {
    let rows = sqlx::query(
        "SELECT id, min_qty, unit_price_amount, trim(currency) AS currency
         FROM price_tiers
         WHERE price_version_id = $1
         ORDER BY min_qty ASC",
    )
    .bind(price_version_id)
    .fetch_all(&mut *conn)
    .await
    .map_err(|_| ApiError::internal("failed to load crate price tiers"))?;

    rows.into_iter()
        .map(|row| {
            Ok(PriceTierDto {
                id: row
                    .try_get("id")
                    .map_err(|_| ApiError::internal("invalid tier row"))?,
                min_qty: row
                    .try_get("min_qty")
                    .map_err(|_| ApiError::internal("invalid tier row"))?,
                unit_price: MoneyDto {
                    amount: row
                        .try_get("unit_price_amount")
                        .map_err(|_| ApiError::internal("invalid tier row"))?,
                    currency: row
                        .try_get("currency")
                        .map_err(|_| ApiError::internal("invalid tier row"))?,
                },
            })
        })
        .collect()
}

pub(crate) fn build_price_schedule(tiers: &[PriceTierDto]) -> Result<PriceSchedule, ApiError> {
    let domain_tiers: Vec<PriceTier> = tiers
        .iter()
        .map(|t| {
            let money =
                Money::try_new(t.unit_price.amount, &t.unit_price.currency).map_err(|e| {
                    ApiError::unprocessable("INVALID_PRICE_SCHEDULE", e.to_string(), vec![])
                })?;
            Ok(PriceTier {
                min_qty: u32::try_from(t.min_qty).unwrap_or(1),
                unit_price: money,
            })
        })
        .collect::<Result<Vec<_>, ApiError>>()?;

    PriceSchedule::try_new(domain_tiers)
        .map_err(|e| ApiError::unprocessable("INVALID_PRICE_SCHEDULE", e.to_string(), vec![]))
}

pub(crate) fn compute_crate_prices(
    tiers: &[PriceTierDto],
    min_seats: i32,
    authorized_seats: i64,
) -> Result<(MoneyDto, MoneyDto), ApiError> {
    let schedule = build_price_schedule(tiers)?;

    let min_seats_u32 = u32::try_from(min_seats).unwrap_or(1);
    let promised = schedule
        .price_for_seats(min_seats_u32)
        .map_err(|e| ApiError::internal(format!("failed to compute promised price: {e}")))?;

    let effective_seats = u32::try_from(authorized_seats)
        .unwrap_or(0)
        .max(min_seats_u32);
    let current = schedule
        .price_for_seats(effective_seats)
        .map_err(|e| ApiError::internal(format!("failed to compute current price: {e}")))?;

    Ok((
        MoneyDto {
            amount: current.amount,
            currency: current.currency.to_string(),
        },
        MoneyDto {
            amount: promised.amount,
            currency: promised.currency.to_string(),
        },
    ))
}

pub(crate) async fn load_crate_summary(
    conn: &mut PgConnection,
    crate_id: Uuid,
) -> Result<CrateSummaryDto, ApiError> {
    let row = sqlx::query(
        "SELECT c.id, trim(c.code) AS code, c.product_id, pr.name AS product_name,
                c.price_version_id, c.host_id, c.min_seats, c.max_seats, c.state, c.version,
                to_char(c.expires_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS expires_at,
                to_char(c.created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS created_at,
                (
                    SELECT COUNT(*)::bigint
                    FROM crate_seats cs
                    JOIN orders o ON o.seat_id = cs.id
                    JOIN payments p ON p.order_id = o.id
                    WHERE cs.crate_id = c.id
                      AND cs.status = 'ACTIVE'
                      AND p.state IN ('AUTHORIZED', 'CAPTURED')
                ) AS authorized_seats
         FROM crates c
         JOIN products pr ON pr.id = c.product_id
         WHERE c.id = $1",
    )
    .bind(crate_id)
    .fetch_optional(&mut *conn)
    .await
    .map_err(|_| ApiError::internal("failed to load crate"))?;

    let Some(row) = row else {
        return Err(ApiError::not_found("CRATE_NOT_FOUND", "Crate not found."));
    };

    let price_version_id: Uuid = row
        .try_get("price_version_id")
        .map_err(|_| ApiError::internal("invalid crate row"))?;
    let min_seats: i32 = row
        .try_get("min_seats")
        .map_err(|_| ApiError::internal("invalid crate row"))?;
    let authorized_seats: i64 = row
        .try_get("authorized_seats")
        .map_err(|_| ApiError::internal("invalid crate row"))?;

    let tiers = load_crate_tiers(conn, price_version_id).await?;
    let (current_unit_price, promised_max_unit_price) =
        compute_crate_prices(&tiers, min_seats, authorized_seats)?;

    Ok(CrateSummaryDto {
        id: row
            .try_get("id")
            .map_err(|_| ApiError::internal("invalid crate row"))?,
        code: row
            .try_get("code")
            .map_err(|_| ApiError::internal("invalid crate row"))?,
        product_id: row
            .try_get("product_id")
            .map_err(|_| ApiError::internal("invalid crate row"))?,
        product_name: row
            .try_get("product_name")
            .map_err(|_| ApiError::internal("invalid crate row"))?,
        price_version_id,
        host_id: row
            .try_get("host_id")
            .map_err(|_| ApiError::internal("invalid crate row"))?,
        min_seats,
        max_seats: row
            .try_get("max_seats")
            .map_err(|_| ApiError::internal("invalid crate row"))?,
        authorized_seats,
        current_unit_price,
        promised_max_unit_price,
        state: row
            .try_get("state")
            .map_err(|_| ApiError::internal("invalid crate row"))?,
        version: row
            .try_get("version")
            .map_err(|_| ApiError::internal("invalid crate row"))?,
        expires_at: row
            .try_get("expires_at")
            .map_err(|_| ApiError::internal("invalid crate row"))?,
        created_at: row
            .try_get("created_at")
            .map_err(|_| ApiError::internal("invalid crate row"))?,
    })
}

pub(crate) async fn load_crate_seats(
    conn: &mut PgConnection,
    crate_id: Uuid,
) -> Result<Vec<CrateSeatDto>, ApiError> {
    let rows = sqlx::query(
        "SELECT cs.id, cs.crate_id, cs.user_id,
                p.id AS payment_id, p.state AS payment_state,
                p.authorized_amount, p.captured_amount, trim(p.currency) AS currency,
                to_char(cs.joined_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS joined_at
         FROM crate_seats cs
         JOIN orders o ON o.seat_id = cs.id
         JOIN payments p ON p.order_id = o.id
         WHERE cs.crate_id = $1 AND cs.status = 'ACTIVE'
         ORDER BY cs.joined_at ASC, cs.id ASC",
    )
    .bind(crate_id)
    .fetch_all(&mut *conn)
    .await
    .map_err(|_| ApiError::internal("failed to load crate seats"))?;

    rows.into_iter()
        .map(|row| {
            let currency: String = row
                .try_get("currency")
                .map_err(|_| ApiError::internal("invalid seat row"))?;
            let authorized_amount: i64 = row
                .try_get("authorized_amount")
                .map_err(|_| ApiError::internal("invalid seat row"))?;
            let captured_amount: Option<i64> = row
                .try_get("captured_amount")
                .map_err(|_| ApiError::internal("invalid seat row"))?;

            Ok(CrateSeatDto {
                id: row
                    .try_get("id")
                    .map_err(|_| ApiError::internal("invalid seat row"))?,
                crate_id: row
                    .try_get("crate_id")
                    .map_err(|_| ApiError::internal("invalid seat row"))?,
                user_id: row
                    .try_get("user_id")
                    .map_err(|_| ApiError::internal("invalid seat row"))?,
                payment_id: row
                    .try_get("payment_id")
                    .map_err(|_| ApiError::internal("invalid seat row"))?,
                payment_state: row
                    .try_get("payment_state")
                    .map_err(|_| ApiError::internal("invalid seat row"))?,
                authorized_amount: MoneyDto {
                    amount: authorized_amount,
                    currency: currency.clone(),
                },
                captured_amount: captured_amount.map(|amount| MoneyDto { amount, currency }),
                joined_at: row
                    .try_get("joined_at")
                    .map_err(|_| ApiError::internal("invalid seat row"))?,
            })
        })
        .collect()
}

pub(crate) async fn load_crate_detail(
    conn: &mut PgConnection,
    crate_id: Uuid,
) -> Result<CrateDetailDto, ApiError> {
    let summary = load_crate_summary(conn, crate_id).await?;
    let tiers = load_crate_tiers(conn, summary.price_version_id).await?;
    let seats = load_crate_seats(conn, crate_id).await?;

    Ok(CrateDetailDto {
        id: summary.id,
        code: summary.code,
        product_id: summary.product_id,
        product_name: summary.product_name,
        price_version_id: summary.price_version_id,
        host_id: summary.host_id,
        min_seats: summary.min_seats,
        max_seats: summary.max_seats,
        authorized_seats: summary.authorized_seats,
        current_unit_price: summary.current_unit_price,
        promised_max_unit_price: summary.promised_max_unit_price,
        state: summary.state,
        version: summary.version,
        expires_at: summary.expires_at,
        created_at: summary.created_at,
        tiers,
        seats,
    })
}

pub async fn create_crate(
    State(state): State<AppState>,
    auth_user: AuthUser,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, ApiError> {
    let idem_key = require_idempotency_key(&headers)?;
    let req: CreateCrateRequest = serde_json::from_slice(&body).map_err(|_| {
        ApiError::unprocessable("INVALID_JSON", "Malformed JSON request body.", vec![])
    })?;

    let config = CrateConfig::try_new(req.min_seats, req.max_seats, req.duration_hours)
        .map_err(|e| ApiError::unprocessable("INVALID_CRATE_CONFIG", e.to_string(), vec![]))?;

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
         WHERE id = $1 AND demo_id IS NOT DISTINCT FROM $2",
    )
    .bind(req.product_id)
    .bind(auth_user.demo_id)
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

    let tiers = load_crate_tiers(&mut tx, price_version_id).await?;
    let schedule = build_price_schedule(&tiers)?;
    schedule.validate_for_crate(config.min_seats).map_err(|e| {
        ApiError::unprocessable("FIRST_TIER_EXCEEDS_MIN_SEATS", e.to_string(), vec![])
    })?;

    let crate_id = Uuid::new_v4();
    let duration_hours_i64 = i64::from(config.duration_hours);
    let min_seats_i32 = i32::try_from(config.min_seats).unwrap_or(1);
    let max_seats_i32 = i32::try_from(config.max_seats).unwrap_or(25);

    let mut inserted = false;
    for _ in 0..8 {
        let code = generate_crate_code();
        let res = sqlx::query(
            "INSERT INTO crates (
                id, demo_id, code, product_id, price_version_id, host_id,
                min_seats, max_seats, state, version, expires_at
             )
             VALUES (
                $1, $9, $2, $3, $4, $5,
                $6, $7, 'OPEN', 1, clock_timestamp() + ($8 * INTERVAL '1 hour')
             )
             ON CONFLICT (demo_id, code) DO NOTHING",
        )
        .bind(crate_id)
        .bind(&code)
        .bind(req.product_id)
        .bind(price_version_id)
        .bind(auth_user.id)
        .bind(min_seats_i32)
        .bind(max_seats_i32)
        .bind(duration_hours_i64)
        .bind(auth_user.demo_id)
        .execute(&mut *tx)
        .await
        .map_err(|_| ApiError::internal("failed to create crate"))?;

        if res.rows_affected() == 1 {
            inserted = true;
            break;
        }
    }

    if !inserted {
        return Err(ApiError::internal("failed to allocate unique crate code"));
    }

    let detail = load_crate_detail(&mut tx, crate_id).await?;
    record_audit_event_scoped(
        &mut tx,
        auth_user.demo_id,
        Some(auth_user.id),
        "crate",
        &crate_id.to_string(),
        "crate.created",
        serde_json::json!({
            "state": detail.state,
            "version": detail.version,
            "min_seats": detail.min_seats,
            "max_seats": detail.max_seats,
        }),
    )
    .await?;
    notify_crate_updated(&mut tx, crate_id).await?;
    let payload = complete_idempotent(
        &mut tx,
        auth_user.id,
        &idem_key,
        StatusCode::CREATED,
        &detail,
    )
    .await?;

    tx.commit()
        .await
        .map_err(|_| ApiError::internal("failed to commit crate creation"))?;

    Ok((StatusCode::CREATED, Json(payload)).into_response())
}

pub async fn list_crates(
    State(state): State<AppState>,
    auth_user: AuthUser,
    Query(query): Query<ListCratesQuery>,
) -> Result<Json<CratePageDto>, ApiError> {
    let limit = query.limit.unwrap_or(20).clamp(1, 100);
    let cursor_id = query
        .cursor
        .as_deref()
        .map(Uuid::parse_str)
        .transpose()
        .map_err(|_| ApiError::bad_request("INVALID_CURSOR", "Invalid pagination cursor."))?;
    let state_filter = query
        .state
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let mut conn = state
        .pool
        .acquire()
        .await
        .map_err(|_| ApiError::internal("failed to acquire db connection"))?;

    let rows = sqlx::query(
        "SELECT DISTINCT c.id
         FROM crates c
         LEFT JOIN crate_seats cs ON cs.crate_id = c.id AND cs.user_id = $1 AND cs.status = 'ACTIVE'
         WHERE c.demo_id IS NOT DISTINCT FROM $5
           AND (c.host_id = $1 OR cs.id IS NOT NULL)
           AND ($2::text IS NULL OR c.state = $2)
           AND ($3::uuid IS NULL OR c.id > $3)
         ORDER BY c.id ASC
         LIMIT $4",
    )
    .bind(auth_user.id)
    .bind(state_filter)
    .bind(cursor_id)
    .bind(limit + 1)
    .bind(auth_user.demo_id)
    .fetch_all(&mut *conn)
    .await
    .map_err(|_| ApiError::internal("failed to list crates"))?;

    let has_more = rows.len() as i64 > limit;
    let mut items = Vec::new();
    for row in rows.into_iter().take(limit as usize) {
        let id: Uuid = row
            .try_get("id")
            .map_err(|_| ApiError::internal("invalid crate id row"))?;
        items.push(load_crate_summary(&mut conn, id).await?);
    }

    let next_cursor = if has_more {
        items.last().map(|c| c.id.to_string())
    } else {
        None
    };

    Ok(Json(CratePageDto {
        items,
        page: PageInfoDto {
            next_cursor,
            has_more,
        },
    }))
}

pub async fn preview_crate_by_code(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(code): Path<String>,
) -> Result<Json<CratePreviewDto>, ApiError> {
    let demo_id =
        AuthUser::from_optional_headers(&headers, &state.config.jwt_secret).and_then(|u| u.demo_id);
    let normalized = code.trim().to_ascii_uppercase();
    if !is_valid_crockford_code(&normalized) {
        return Err(ApiError::not_found("CRATE_NOT_FOUND", "Crate not found."));
    }

    let mut conn = state
        .pool
        .acquire()
        .await
        .map_err(|_| ApiError::internal("failed to acquire db connection"))?;

    let row = sqlx::query(
        "SELECT c.id, trim(c.code) AS code, c.product_id, pr.name AS product_name,
                v.name AS vendor_name, c.price_version_id, c.min_seats, c.max_seats,
                c.state, c.version,
                to_char(c.expires_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS expires_at,
                (
                    SELECT COUNT(*)::bigint
                    FROM crate_seats cs
                    JOIN orders o ON o.seat_id = cs.id
                    JOIN payments p ON p.order_id = o.id
                    WHERE cs.crate_id = c.id
                      AND cs.status = 'ACTIVE'
                      AND p.state IN ('AUTHORIZED', 'CAPTURED')
                ) AS authorized_seats
         FROM crates c
         JOIN products pr ON pr.id = c.product_id
         JOIN vendors v ON v.id = pr.vendor_id
         WHERE c.code = $1 AND c.demo_id IS NOT DISTINCT FROM $2",
    )
    .bind(&normalized)
    .bind(demo_id)
    .fetch_optional(&mut *conn)
    .await
    .map_err(|_| ApiError::internal("failed to preview crate"))?;

    let Some(row) = row else {
        return Err(ApiError::not_found("CRATE_NOT_FOUND", "Crate not found."));
    };

    let price_version_id: Uuid = row
        .try_get("price_version_id")
        .map_err(|_| ApiError::internal("invalid preview row"))?;
    let min_seats: i32 = row
        .try_get("min_seats")
        .map_err(|_| ApiError::internal("invalid preview row"))?;
    let authorized_seats: i64 = row
        .try_get("authorized_seats")
        .map_err(|_| ApiError::internal("invalid preview row"))?;
    let tiers = load_crate_tiers(&mut conn, price_version_id).await?;
    let (current_unit_price, promised_max_unit_price) =
        compute_crate_prices(&tiers, min_seats, authorized_seats)?;

    Ok(Json(CratePreviewDto {
        id: row
            .try_get("id")
            .map_err(|_| ApiError::internal("invalid preview row"))?,
        code: row
            .try_get("code")
            .map_err(|_| ApiError::internal("invalid preview row"))?,
        product_id: row
            .try_get("product_id")
            .map_err(|_| ApiError::internal("invalid preview row"))?,
        product_name: row
            .try_get("product_name")
            .map_err(|_| ApiError::internal("invalid preview row"))?,
        vendor_name: row
            .try_get("vendor_name")
            .map_err(|_| ApiError::internal("invalid preview row"))?,
        min_seats,
        max_seats: row
            .try_get("max_seats")
            .map_err(|_| ApiError::internal("invalid preview row"))?,
        authorized_seats,
        current_unit_price,
        promised_max_unit_price,
        state: row
            .try_get("state")
            .map_err(|_| ApiError::internal("invalid preview row"))?,
        version: row
            .try_get("version")
            .map_err(|_| ApiError::internal("invalid preview row"))?,
        expires_at: row
            .try_get("expires_at")
            .map_err(|_| ApiError::internal("invalid preview row"))?,
        tiers,
    }))
}

pub async fn get_crate_detail(
    State(state): State<AppState>,
    auth_user: AuthUser,
    Path(crate_id): Path<Uuid>,
) -> Result<Json<CrateDetailDto>, ApiError> {
    let mut conn = state
        .pool
        .acquire()
        .await
        .map_err(|_| ApiError::internal("failed to acquire db connection"))?;

    let crate_demo_id: Option<Uuid> =
        sqlx::query_scalar("SELECT demo_id FROM crates WHERE id = $1")
            .bind(crate_id)
            .fetch_optional(&mut *conn)
            .await
            .map_err(|_| ApiError::internal("failed to check crate scope"))?
            .flatten();
    if crate_demo_id != auth_user.demo_id {
        return Err(ApiError::not_found("CRATE_NOT_FOUND", "Crate not found."));
    }

    let detail = load_crate_detail(&mut conn, crate_id).await?;
    let is_member =
        detail.host_id == auth_user.id || detail.seats.iter().any(|s| s.user_id == auth_user.id);
    if !is_member {
        return Err(ApiError::forbidden(
            "FORBIDDEN",
            "You do not have access to this crate.",
        ));
    }

    Ok(Json(detail))
}
