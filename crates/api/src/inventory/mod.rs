pub mod crypto;

use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use sqlx::Row;
use uuid::Uuid;

use crate::auth::guards::VendorAccount;
use crate::catalog::PageInfoDto;
use crate::error::ApiError;
use crate::state::AppState;

use self::crypto::encrypt_license_key;

#[derive(Debug, Deserialize)]
pub struct UploadLicenseKeysRequest {
    pub keys: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct UploadLicenseKeysResponse {
    pub product_id: Uuid,
    pub added_count: i64,
    pub available_keys: i64,
}

#[derive(Debug, Serialize)]
pub struct InventorySummaryDto {
    pub product_id: Uuid,
    pub available_keys: i64,
    pub reserved_keys: i64,
    pub issued_keys: i64,
}

#[derive(Debug, Deserialize)]
pub struct LedgerQuery {
    pub cursor: Option<String>,
    pub limit: Option<i64>,
}

#[derive(Debug, Serialize)]
pub struct InventoryLedgerEntryDto {
    pub id: i64,
    pub product_id: Uuid,
    pub delta: i32,
    pub reason: String,
    pub reference_id: String,
    pub created_at: String,
}

#[derive(Debug, Serialize)]
pub struct InventoryLedgerPageDto {
    pub items: Vec<InventoryLedgerEntryDto>,
    pub page: PageInfoDto,
}

fn require_idempotency_key(headers: &HeaderMap) -> Result<String, ApiError> {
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

pub async fn upload_keys(
    State(state): State<AppState>,
    vendor: VendorAccount,
    Path(product_id): Path<Uuid>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, ApiError> {
    let idem_key = require_idempotency_key(&headers)?;
    let req: UploadLicenseKeysRequest = serde_json::from_slice(&body).map_err(|_| {
        ApiError::unprocessable("INVALID_JSON", "Malformed JSON request body.", vec![])
    })?;

    if req.keys.is_empty() || req.keys.len() > 500 || req.keys.iter().any(|k| k.trim().is_empty()) {
        return Err(ApiError::unprocessable(
            "INVALID_KEYS",
            "keys must contain between 1 and 500 non-empty license keys.",
            vec![],
        ));
    }

    let request_hash = Sha256::digest(&body).to_vec();

    let mut tx = state
        .pool
        .begin()
        .await
        .map_err(|_| ApiError::internal("failed to begin transaction"))?;

    let existing_idem = sqlx::query(
        "SELECT request_hash, state, response_status, response_body
         FROM idempotency_keys
         WHERE user_id = $1 AND idempotency_key = $2
         FOR UPDATE",
    )
    .bind(vendor.user.id)
    .bind(&idem_key)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|_| ApiError::internal("failed to query idempotency key"))?;

    if let Some(row) = existing_idem {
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
        let idem_state: String = row
            .try_get("state")
            .map_err(|_| ApiError::internal("invalid idempotency row"))?;
        if idem_state == "IN_PROGRESS" {
            return Err(ApiError::conflict(
                "IDEMPOTENCY_IN_FLIGHT",
                "A request with this Idempotency-Key is still running.",
            ));
        }
        let status_code: i32 = row
            .try_get("response_status")
            .map_err(|_| ApiError::internal("invalid idempotency row"))?;
        let resp_body: Value = row
            .try_get("response_body")
            .map_err(|_| ApiError::internal("invalid idempotency row"))?;
        let status = StatusCode::from_u16(u16::try_from(status_code).unwrap_or(201))
            .unwrap_or(StatusCode::CREATED);
        return Ok((status, Json(resp_body)).into_response());
    }

    sqlx::query(
        "INSERT INTO idempotency_keys (user_id, idempotency_key, request_hash, state, expires_at)
         VALUES ($1, $2, $3, 'IN_PROGRESS', clock_timestamp() + INTERVAL '24 hours')",
    )
    .bind(vendor.user.id)
    .bind(&idem_key)
    .bind(&request_hash)
    .execute(&mut *tx)
    .await
    .map_err(|_| ApiError::internal("failed to reserve idempotency key"))?;

    let product_row =
        sqlx::query("SELECT vendor_id FROM products WHERE id = $1 AND demo_id IS NULL FOR UPDATE")
            .bind(product_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(|_| ApiError::internal("failed to lock product"))?;

    let Some(product_row) = product_row else {
        return Err(ApiError::not_found(
            "PRODUCT_NOT_FOUND",
            "Product not found.",
        ));
    };
    let owner_vendor_id: Uuid = product_row
        .try_get("vendor_id")
        .map_err(|_| ApiError::internal("invalid product row"))?;
    if owner_vendor_id != vendor.vendor_id {
        return Err(ApiError::forbidden(
            "FORBIDDEN",
            "Vendors may only upload keys for their own products.",
        ));
    }

    let mut added_count: i64 = 0;
    for raw_key in &req.keys {
        let encrypted = encrypt_license_key(
            product_id,
            raw_key.trim(),
            &state.config.key_encryption_secret,
        )?;
        let key_id = Uuid::new_v4();
        let res = sqlx::query(
            "INSERT INTO license_keys (id, demo_id, product_id, key_value, state)
             VALUES ($1, NULL, $2, $3, 'AVAILABLE')
             ON CONFLICT (product_id, key_value) DO NOTHING",
        )
        .bind(key_id)
        .bind(product_id)
        .bind(&encrypted)
        .execute(&mut *tx)
        .await
        .map_err(|_| ApiError::internal("failed to insert license key"))?;

        if res.rows_affected() == 1 {
            added_count += 1;
            sqlx::query(
                "INSERT INTO inventory_ledger (demo_id, product_id, license_key_id, delta, reason, reference_id)
                 VALUES (NULL, $1, $2, 1, 'VENDOR_UPLOAD', $3)",
            )
            .bind(product_id)
            .bind(key_id)
            .bind(&idem_key)
            .execute(&mut *tx)
            .await
            .map_err(|_| ApiError::internal("failed to append inventory ledger"))?;
        }
    }

    let available_keys: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM license_keys WHERE product_id = $1 AND state = 'AVAILABLE'",
    )
    .bind(product_id)
    .fetch_one(&mut *tx)
    .await
    .map_err(|_| ApiError::internal("failed to count available keys"))?;

    let payload = UploadLicenseKeysResponse {
        product_id,
        added_count,
        available_keys,
    };
    let payload_json =
        serde_json::to_value(&payload).map_err(|_| ApiError::internal("json encode error"))?;

    sqlx::query(
        "UPDATE idempotency_keys
         SET state = 'COMPLETED', response_status = 201, response_body = $3
         WHERE user_id = $1 AND idempotency_key = $2",
    )
    .bind(vendor.user.id)
    .bind(&idem_key)
    .bind(&payload_json)
    .execute(&mut *tx)
    .await
    .map_err(|_| ApiError::internal("failed to complete idempotency key"))?;

    tx.commit()
        .await
        .map_err(|_| ApiError::internal("failed to commit key upload"))?;

    Ok((StatusCode::CREATED, Json(payload)).into_response())
}

pub async fn get_inventory(
    State(state): State<AppState>,
    vendor: VendorAccount,
    Path(product_id): Path<Uuid>,
) -> Result<Json<InventorySummaryDto>, ApiError> {
    let owner_vendor_id: Option<Uuid> =
        sqlx::query_scalar("SELECT vendor_id FROM products WHERE id = $1 AND demo_id IS NULL")
            .bind(product_id)
            .fetch_optional(&state.pool)
            .await
            .map_err(|_| ApiError::internal("failed to query product"))?;

    let Some(owner_vendor_id) = owner_vendor_id else {
        return Err(ApiError::not_found(
            "PRODUCT_NOT_FOUND",
            "Product not found.",
        ));
    };
    if owner_vendor_id != vendor.vendor_id {
        return Err(ApiError::forbidden(
            "FORBIDDEN",
            "Vendors may only view inventory for their own products.",
        ));
    }

    let row = sqlx::query(
        "SELECT
            COUNT(*) FILTER (WHERE state = 'AVAILABLE') AS available_keys,
            COUNT(*) FILTER (WHERE state = 'RESERVED') AS reserved_keys,
            COUNT(*) FILTER (WHERE state = 'ISSUED') AS issued_keys
         FROM license_keys
         WHERE product_id = $1",
    )
    .bind(product_id)
    .fetch_one(&state.pool)
    .await
    .map_err(|_| ApiError::internal("failed to summarize inventory"))?;

    Ok(Json(InventorySummaryDto {
        product_id,
        available_keys: row
            .try_get("available_keys")
            .map_err(|_| ApiError::internal("invalid inventory row"))?,
        reserved_keys: row
            .try_get("reserved_keys")
            .map_err(|_| ApiError::internal("invalid inventory row"))?,
        issued_keys: row
            .try_get("issued_keys")
            .map_err(|_| ApiError::internal("invalid inventory row"))?,
    }))
}

pub async fn list_inventory_ledger(
    State(state): State<AppState>,
    vendor: VendorAccount,
    Path(product_id): Path<Uuid>,
    Query(query): Query<LedgerQuery>,
) -> Result<Json<InventoryLedgerPageDto>, ApiError> {
    let owner_vendor_id: Option<Uuid> =
        sqlx::query_scalar("SELECT vendor_id FROM products WHERE id = $1 AND demo_id IS NULL")
            .bind(product_id)
            .fetch_optional(&state.pool)
            .await
            .map_err(|_| ApiError::internal("failed to query product"))?;

    let Some(owner_vendor_id) = owner_vendor_id else {
        return Err(ApiError::not_found(
            "PRODUCT_NOT_FOUND",
            "Product not found.",
        ));
    };
    if owner_vendor_id != vendor.vendor_id {
        return Err(ApiError::forbidden(
            "FORBIDDEN",
            "Vendors may only view ledger entries for their own products.",
        ));
    }

    let limit = query.limit.unwrap_or(20).clamp(1, 100);
    let cursor_id = query
        .cursor
        .as_deref()
        .map(|s| s.parse::<i64>())
        .transpose()
        .map_err(|_| ApiError::bad_request("INVALID_CURSOR", "Invalid ledger cursor."))?;

    let rows = sqlx::query(
        "SELECT id, product_id, delta, reason, reference_id,
                to_char(created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS created_at
         FROM inventory_ledger
         WHERE product_id = $1
           AND ($2::bigint IS NULL OR id < $2)
         ORDER BY id DESC
         LIMIT $3",
    )
    .bind(product_id)
    .bind(cursor_id)
    .bind(limit + 1)
    .fetch_all(&state.pool)
    .await
    .map_err(|_| ApiError::internal("failed to list inventory ledger"))?;

    let has_more = rows.len() as i64 > limit;
    let mut items = Vec::new();
    for row in rows.into_iter().take(limit as usize) {
        items.push(InventoryLedgerEntryDto {
            id: row
                .try_get("id")
                .map_err(|_| ApiError::internal("invalid ledger row"))?,
            product_id: row
                .try_get("product_id")
                .map_err(|_| ApiError::internal("invalid ledger row"))?,
            delta: row
                .try_get("delta")
                .map_err(|_| ApiError::internal("invalid ledger row"))?,
            reason: row
                .try_get("reason")
                .map_err(|_| ApiError::internal("invalid ledger row"))?,
            reference_id: row
                .try_get("reference_id")
                .map_err(|_| ApiError::internal("invalid ledger row"))?,
            created_at: row
                .try_get("created_at")
                .map_err(|_| ApiError::internal("invalid ledger row"))?,
        });
    }

    let next_cursor = if has_more {
        items.last().map(|e| e.id.to_string())
    } else {
        None
    };

    Ok(Json(InventoryLedgerPageDto {
        items,
        page: PageInfoDto {
            next_cursor,
            has_more,
        },
    }))
}
