use axum::extract::{Path, Query, State};
use axum::Json;
use serde::{Deserialize, Serialize};
use sqlx::Row;
use uuid::Uuid;

use crate::auth::AuthUser;
use crate::catalog::PageInfoDto;
use crate::error::ApiError;
use crate::inventory::crypto::{decrypt_license_key, encrypt_license_key};
use crate::state::AppState;

#[derive(Debug, Deserialize)]
pub struct LicensesQuery {
    pub cursor: Option<String>,
    pub limit: Option<i64>,
}

#[derive(Debug, Deserialize)]
pub struct VerifyLicenseQuery {
    pub key: String,
    pub product_id: Option<Uuid>,
}

#[derive(Debug, Serialize)]
pub struct LicenseKeySummaryDto {
    pub id: Uuid,
    pub order_id: Uuid,
    pub product_id: Uuid,
    pub product_name: String,
    pub key_value: String,
    pub issued_at: String,
}

#[derive(Debug, Serialize)]
pub struct LicenseKeyPageDto {
    pub items: Vec<LicenseKeySummaryDto>,
    pub page: PageInfoDto,
}

#[derive(Debug, Serialize)]
pub struct VerifyLicenseResponse {
    pub valid: bool,
    pub product_id: Option<Uuid>,
    pub product_name: Option<String>,
}

pub async fn list_owned_licenses(
    State(state): State<AppState>,
    auth_user: AuthUser,
    Query(query): Query<LicensesQuery>,
) -> Result<Json<LicenseKeyPageDto>, ApiError> {
    let limit = query.limit.unwrap_or(20).clamp(1, 100);
    let cursor_id = query
        .cursor
        .as_deref()
        .map(Uuid::parse_str)
        .transpose()
        .map_err(|_| ApiError::bad_request("INVALID_CURSOR", "Invalid license cursor."))?;

    let rows = sqlx::query(
        "SELECT lk.id, o.id AS order_id, lk.product_id, pr.name AS product_name,
                lk.key_value,
                to_char(lk.issued_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS issued_at
         FROM license_keys lk
         JOIN crate_seats cs ON cs.id = lk.reserved_seat_id
         JOIN orders o ON o.seat_id = cs.id
         JOIN products pr ON pr.id = lk.product_id
         WHERE o.user_id = $1 AND lk.state = 'ISSUED' AND lk.demo_id IS NOT DISTINCT FROM $4
           AND ($2::uuid IS NULL OR lk.id > $2)
         ORDER BY lk.id ASC
         LIMIT $3",
    )
    .bind(auth_user.id)
    .bind(cursor_id)
    .bind(limit + 1)
    .bind(auth_user.demo_id)
    .fetch_all(&state.pool)
    .await
    .map_err(|_| ApiError::internal("failed to list owned licenses"))?;

    let has_more = rows.len() as i64 > limit;
    let mut items = Vec::new();
    for row in rows.into_iter().take(limit as usize) {
        let encrypted: String = row
            .try_get("key_value")
            .map_err(|_| ApiError::internal("invalid license row"))?;
        let plaintext = decrypt_license_key(&encrypted, &state.config.key_encryption_secret)?;

        items.push(LicenseKeySummaryDto {
            id: row
                .try_get("id")
                .map_err(|_| ApiError::internal("invalid license row"))?,
            order_id: row
                .try_get("order_id")
                .map_err(|_| ApiError::internal("invalid license row"))?,
            product_id: row
                .try_get("product_id")
                .map_err(|_| ApiError::internal("invalid license row"))?,
            product_name: row
                .try_get("product_name")
                .map_err(|_| ApiError::internal("invalid license row"))?,
            key_value: plaintext,
            issued_at: row
                .try_get("issued_at")
                .map_err(|_| ApiError::internal("invalid license row"))?,
        });
    }

    let next_cursor = if has_more {
        items.last().map(|l| l.id.to_string())
    } else {
        None
    };

    Ok(Json(LicenseKeyPageDto {
        items,
        page: PageInfoDto {
            next_cursor,
            has_more,
        },
    }))
}

pub async fn get_owned_license(
    State(state): State<AppState>,
    auth_user: AuthUser,
    Path(license_id): Path<Uuid>,
) -> Result<Json<LicenseKeySummaryDto>, ApiError> {
    let row = sqlx::query(
        "SELECT lk.id, o.id AS order_id, lk.product_id, pr.name AS product_name,
                lk.key_value,
                to_char(lk.issued_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS issued_at
         FROM license_keys lk
         JOIN crate_seats cs ON cs.id = lk.reserved_seat_id
         JOIN orders o ON o.seat_id = cs.id
         JOIN products pr ON pr.id = lk.product_id
         WHERE lk.id = $1 AND o.user_id = $2 AND lk.state = 'ISSUED' AND lk.demo_id IS NOT DISTINCT FROM $3",
    )
    .bind(license_id)
    .bind(auth_user.id)
    .bind(auth_user.demo_id)
    .fetch_optional(&state.pool)
    .await
    .map_err(|_| ApiError::internal("failed to load license"))?;

    let Some(row) = row else {
        return Err(ApiError::not_found(
            "LICENSE_NOT_FOUND",
            "License key not found.",
        ));
    };

    let encrypted: String = row
        .try_get("key_value")
        .map_err(|_| ApiError::internal("invalid license row"))?;
    let plaintext = decrypt_license_key(&encrypted, &state.config.key_encryption_secret)?;

    Ok(Json(LicenseKeySummaryDto {
        id: row
            .try_get("id")
            .map_err(|_| ApiError::internal("invalid license row"))?,
        order_id: row
            .try_get("order_id")
            .map_err(|_| ApiError::internal("invalid license row"))?,
        product_id: row
            .try_get("product_id")
            .map_err(|_| ApiError::internal("invalid license row"))?,
        product_name: row
            .try_get("product_name")
            .map_err(|_| ApiError::internal("invalid license row"))?,
        key_value: plaintext,
        issued_at: row
            .try_get("issued_at")
            .map_err(|_| ApiError::internal("invalid license row"))?,
    }))
}

pub async fn verify_license(
    State(state): State<AppState>,
    Query(query): Query<VerifyLicenseQuery>,
) -> Result<Json<VerifyLicenseResponse>, ApiError> {
    let raw_key = query.key.trim();
    if raw_key.is_empty() {
        return Ok(Json(VerifyLicenseResponse {
            valid: false,
            product_id: None,
            product_name: None,
        }));
    }

    if let Some(product_id) = query.product_id {
        let encrypted =
            encrypt_license_key(product_id, raw_key, &state.config.key_encryption_secret)?;
        let row = sqlx::query(
            "SELECT lk.product_id, pr.name AS product_name
             FROM license_keys lk
             JOIN products pr ON pr.id = lk.product_id
             WHERE lk.product_id = $1 AND lk.key_value = $2 AND lk.state = 'ISSUED'",
        )
        .bind(product_id)
        .bind(&encrypted)
        .fetch_optional(&state.pool)
        .await
        .map_err(|_| ApiError::internal("failed to verify license"))?;

        return match row {
            Some(r) => Ok(Json(VerifyLicenseResponse {
                valid: true,
                product_id: Some(
                    r.try_get("product_id")
                        .map_err(|_| ApiError::internal("invalid verify row"))?,
                ),
                product_name: Some(
                    r.try_get("product_name")
                        .map_err(|_| ApiError::internal("invalid verify row"))?,
                ),
            })),
            None => Ok(Json(VerifyLicenseResponse {
                valid: false,
                product_id: None,
                product_name: None,
            })),
        };
    }

    let rows = sqlx::query(
        "SELECT lk.product_id, pr.name AS product_name, lk.key_value
         FROM license_keys lk
         JOIN products pr ON pr.id = lk.product_id
         WHERE lk.state = 'ISSUED' AND lk.demo_id IS NULL",
    )
    .fetch_all(&state.pool)
    .await
    .map_err(|_| ApiError::internal("failed to verify license"))?;

    for row in rows {
        let encrypted: String = row
            .try_get("key_value")
            .map_err(|_| ApiError::internal("invalid verify row"))?;
        if let Ok(decrypted) = decrypt_license_key(&encrypted, &state.config.key_encryption_secret)
        {
            if decrypted == raw_key {
                return Ok(Json(VerifyLicenseResponse {
                    valid: true,
                    product_id: Some(
                        row.try_get("product_id")
                            .map_err(|_| ApiError::internal("invalid verify row"))?,
                    ),
                    product_name: Some(
                        row.try_get("product_name")
                            .map_err(|_| ApiError::internal("invalid verify row"))?,
                    ),
                }));
            }
        }
    }

    Ok(Json(VerifyLicenseResponse {
        valid: false,
        product_id: None,
        product_name: None,
    }))
}
