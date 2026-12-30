use axum::extract::{Path, Query, State};
use axum::http::header::{ETAG, IF_MATCH};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Deserialize;
use sqlx::{PgPool, Row};
use uuid::Uuid;

use crate::auth::guards::VendorAccount;
use crate::error::{ApiError, FieldError};
use crate::state::AppState;
use domain::{Money, PriceSchedule, PriceTier};

use super::{
    MoneyDto, PageInfoDto, PriceTierDto, PriceVersionDto, ProductDetailDto, ProductPageDto,
    ProductSummaryDto,
};

#[derive(Debug, Deserialize)]
pub struct ListQuery {
    pub cursor: Option<String>,
    pub limit: Option<i64>,
}

#[derive(Debug, Deserialize)]
pub struct CreateProductRequest {
    pub slug: String,
    pub name: String,
    pub summary: String,
    pub description: String,
    pub category: String,
}

#[derive(Debug, Deserialize)]
pub struct UpdateProductRequest {
    pub name: Option<String>,
    pub summary: Option<String>,
    pub description: Option<String>,
    pub category: Option<String>,
    pub version: Option<i32>,
}

#[derive(Debug, Deserialize)]
pub struct CreateMoneyInput {
    pub amount: i64,
    pub currency: String,
}

#[derive(Debug, Deserialize)]
pub struct CreateTierInput {
    pub min_qty: u32,
    pub unit_price: CreateMoneyInput,
}

#[derive(Debug, Deserialize)]
pub struct CreatePriceVersionRequest {
    pub tiers: Vec<CreateTierInput>,
}

fn parse_expected_version(
    headers: &HeaderMap,
    body_version: Option<i32>,
) -> Result<Option<i32>, ApiError> {
    if let Some(if_match) = headers.get(IF_MATCH) {
        let raw = if_match
            .to_str()
            .map_err(|_| ApiError::bad_request("INVALID_IF_MATCH", "Invalid If-Match header."))?;
        let trimmed = raw.trim().trim_matches('"');
        let parsed = trimmed
            .parse::<i32>()
            .map_err(|_| ApiError::bad_request("INVALID_IF_MATCH", "Invalid If-Match version."))?;
        return Ok(Some(parsed));
    }
    Ok(body_version)
}

fn with_etag(status: StatusCode, detail: ProductDetailDto) -> Result<Response, ApiError> {
    let mut headers = HeaderMap::new();
    let etag = HeaderValue::from_str(&format!("\"{}\"", detail.version))
        .map_err(|_| ApiError::internal("invalid etag"))?;
    headers.insert(ETAG, etag);
    Ok((status, headers, Json(detail)).into_response())
}

pub async fn load_price_version(
    pool: &PgPool,
    price_version_id: Uuid,
) -> Result<PriceVersionDto, ApiError> {
    let pv_row = sqlx::query(
        "SELECT id, version, state, to_char(published_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS published_at
         FROM price_versions
         WHERE id = $1",
    )
    .bind(price_version_id)
    .fetch_one(pool)
    .await
    .map_err(|_| ApiError::internal("failed to load price version"))?;

    let tier_rows = sqlx::query(
        "SELECT id, min_qty, unit_price_amount, trim(currency) AS currency
         FROM price_tiers
         WHERE price_version_id = $1
         ORDER BY min_qty ASC",
    )
    .bind(price_version_id)
    .fetch_all(pool)
    .await
    .map_err(|_| ApiError::internal("failed to load price tiers"))?;

    let mut tiers = Vec::with_capacity(tier_rows.len());
    for row in tier_rows {
        tiers.push(PriceTierDto {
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
        });
    }

    Ok(PriceVersionDto {
        id: pv_row
            .try_get("id")
            .map_err(|_| ApiError::internal("invalid price version row"))?,
        version: pv_row
            .try_get("version")
            .map_err(|_| ApiError::internal("invalid price version row"))?,
        state: pv_row
            .try_get("state")
            .map_err(|_| ApiError::internal("invalid price version row"))?,
        published_at: pv_row
            .try_get("published_at")
            .map_err(|_| ApiError::internal("invalid price version row"))?,
        tiers,
    })
}

pub async fn load_product_detail(
    pool: &PgPool,
    product_id: Uuid,
) -> Result<ProductDetailDto, ApiError> {
    let row = sqlx::query(
        "SELECT p.id, p.vendor_id, v.name AS vendor_name, p.slug, p.name, p.summary,
                p.description, p.category, p.state, p.version, p.active_price_version_id,
                (SELECT COUNT(*) FROM license_keys lk WHERE lk.product_id = p.id AND lk.state = 'AVAILABLE') AS available_keys
         FROM products p
         JOIN vendors v ON v.id = p.vendor_id
         WHERE p.id = $1",
    )
    .bind(product_id)
    .fetch_optional(pool)
    .await
    .map_err(|_| ApiError::internal("failed to load product"))?;

    let Some(row) = row else {
        return Err(ApiError::not_found(
            "PRODUCT_NOT_FOUND",
            "Product not found.",
        ));
    };

    let active_pv_id: Option<Uuid> = row
        .try_get("active_price_version_id")
        .map_err(|_| ApiError::internal("invalid product row"))?;
    let active_price_version = match active_pv_id {
        Some(pv_id) => Some(load_price_version(pool, pv_id).await?),
        None => None,
    };

    Ok(ProductDetailDto {
        id: row
            .try_get("id")
            .map_err(|_| ApiError::internal("invalid product row"))?,
        vendor_id: row
            .try_get("vendor_id")
            .map_err(|_| ApiError::internal("invalid product row"))?,
        vendor_name: row
            .try_get("vendor_name")
            .map_err(|_| ApiError::internal("invalid product row"))?,
        slug: row
            .try_get("slug")
            .map_err(|_| ApiError::internal("invalid product row"))?,
        name: row
            .try_get("name")
            .map_err(|_| ApiError::internal("invalid product row"))?,
        summary: row
            .try_get("summary")
            .map_err(|_| ApiError::internal("invalid product row"))?,
        description: row
            .try_get("description")
            .map_err(|_| ApiError::internal("invalid product row"))?,
        category: row
            .try_get("category")
            .map_err(|_| ApiError::internal("invalid product row"))?,
        state: row
            .try_get("state")
            .map_err(|_| ApiError::internal("invalid product row"))?,
        version: row
            .try_get("version")
            .map_err(|_| ApiError::internal("invalid product row"))?,
        available_keys: row
            .try_get("available_keys")
            .map_err(|_| ApiError::internal("invalid product row"))?,
        active_price_version,
    })
}

fn validate_create_product(req: &CreateProductRequest) -> Result<(), ApiError> {
    let mut errors = Vec::new();
    let slug = req.slug.trim();
    if slug.is_empty()
        || !slug
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    {
        errors.push(FieldError {
            field: "slug".into(),
            message: "must contain only lowercase letters, digits, and hyphens".into(),
        });
    }
    if req.name.trim().is_empty() || req.name.trim().len() > 120 {
        errors.push(FieldError {
            field: "name".into(),
            message: "must be between 1 and 120 characters".into(),
        });
    }
    if req.summary.trim().is_empty() || req.summary.trim().len() > 240 {
        errors.push(FieldError {
            field: "summary".into(),
            message: "must be between 1 and 240 characters".into(),
        });
    }
    if req.description.trim().is_empty() {
        errors.push(FieldError {
            field: "description".into(),
            message: "must not be empty".into(),
        });
    }
    if req.category.trim().is_empty() {
        errors.push(FieldError {
            field: "category".into(),
            message: "must not be empty".into(),
        });
    }
    if !errors.is_empty() {
        return Err(ApiError::unprocessable(
            "VALIDATION_ERROR",
            "Product input failed validation.",
            errors,
        ));
    }
    Ok(())
}

pub async fn list_vendor_products(
    State(state): State<AppState>,
    vendor: VendorAccount,
    Query(query): Query<ListQuery>,
) -> Result<Json<ProductPageDto>, ApiError> {
    let limit = query.limit.unwrap_or(20).clamp(1, 100);
    let cursor_id = query
        .cursor
        .as_deref()
        .map(Uuid::parse_str)
        .transpose()
        .map_err(|_| ApiError::bad_request("INVALID_CURSOR", "Invalid pagination cursor."))?;

    let rows = sqlx::query(
        "SELECT p.id, p.vendor_id, v.name AS vendor_name, p.slug, p.name, p.summary,
                p.category, p.state, p.version, p.active_price_version_id
         FROM products p
         JOIN vendors v ON v.id = p.vendor_id
         WHERE p.vendor_id = $1 AND p.demo_id IS NULL
           AND ($2::uuid IS NULL OR p.id > $2)
         ORDER BY p.id ASC
         LIMIT $3",
    )
    .bind(vendor.vendor_id)
    .bind(cursor_id)
    .bind(limit + 1)
    .fetch_all(&state.pool)
    .await
    .map_err(|_| ApiError::internal("failed to list vendor products"))?;

    let has_more = rows.len() as i64 > limit;
    let take = rows.into_iter().take(limit as usize);
    let mut items = Vec::new();
    for row in take {
        let pv_id: Option<Uuid> = row
            .try_get("active_price_version_id")
            .map_err(|_| ApiError::internal("invalid product row"))?;
        let active_price_version = match pv_id {
            Some(id) => Some(load_price_version(&state.pool, id).await?),
            None => None,
        };
        items.push(ProductSummaryDto {
            id: row
                .try_get("id")
                .map_err(|_| ApiError::internal("invalid product row"))?,
            vendor_id: row
                .try_get("vendor_id")
                .map_err(|_| ApiError::internal("invalid product row"))?,
            vendor_name: row
                .try_get("vendor_name")
                .map_err(|_| ApiError::internal("invalid product row"))?,
            slug: row
                .try_get("slug")
                .map_err(|_| ApiError::internal("invalid product row"))?,
            name: row
                .try_get("name")
                .map_err(|_| ApiError::internal("invalid product row"))?,
            summary: row
                .try_get("summary")
                .map_err(|_| ApiError::internal("invalid product row"))?,
            category: row
                .try_get("category")
                .map_err(|_| ApiError::internal("invalid product row"))?,
            state: row
                .try_get("state")
                .map_err(|_| ApiError::internal("invalid product row"))?,
            version: row
                .try_get("version")
                .map_err(|_| ApiError::internal("invalid product row"))?,
            active_price_version,
        });
    }

    let next_cursor = if has_more {
        items.last().map(|item| item.id.to_string())
    } else {
        None
    };

    Ok(Json(ProductPageDto {
        items,
        page: PageInfoDto {
            next_cursor,
            has_more,
        },
    }))
}

pub async fn create_product(
    State(state): State<AppState>,
    vendor: VendorAccount,
    Json(req): Json<CreateProductRequest>,
) -> Result<Response, ApiError> {
    validate_create_product(&req)?;
    let product_id = Uuid::new_v4();

    let insert = sqlx::query(
        "INSERT INTO products (id, demo_id, vendor_id, slug, name, summary, description, category, state)
         VALUES ($1, NULL, $2, $3, $4, $5, $6, $7, 'draft')",
    )
    .bind(product_id)
    .bind(vendor.vendor_id)
    .bind(req.slug.trim())
    .bind(req.name.trim())
    .bind(req.summary.trim())
    .bind(req.description.trim())
    .bind(req.category.trim())
    .execute(&state.pool)
    .await;

    if let Err(err) = insert {
        if let sqlx::Error::Database(db_err) = &err {
            if db_err.code().as_deref() == Some("23505") {
                return Err(ApiError::conflict(
                    "SLUG_EXISTS",
                    "A product with this slug already exists.",
                ));
            }
        }
        return Err(ApiError::internal("failed to create product"));
    }

    let detail = load_product_detail(&state.pool, product_id).await?;
    with_etag(StatusCode::CREATED, detail)
}

pub async fn update_product(
    State(state): State<AppState>,
    vendor: VendorAccount,
    Path(product_id): Path<Uuid>,
    headers: HeaderMap,
    Json(req): Json<UpdateProductRequest>,
) -> Result<Response, ApiError> {
    let expected_version = parse_expected_version(&headers, req.version)?;

    let existing = sqlx::query("SELECT vendor_id FROM products WHERE id = $1 AND demo_id IS NULL")
        .bind(product_id)
        .fetch_optional(&state.pool)
        .await
        .map_err(|_| ApiError::internal("failed to load product"))?;

    let Some(existing) = existing else {
        return Err(ApiError::not_found(
            "PRODUCT_NOT_FOUND",
            "Product not found.",
        ));
    };
    let owner_vendor_id: Uuid = existing
        .try_get("vendor_id")
        .map_err(|_| ApiError::internal("invalid product row"))?;
    if owner_vendor_id != vendor.vendor_id {
        return Err(ApiError::forbidden(
            "FORBIDDEN",
            "Vendors may only modify their own products.",
        ));
    }

    let updated = sqlx::query(
        "UPDATE products
         SET name = COALESCE($3, name),
             summary = COALESCE($4, summary),
             description = COALESCE($5, description),
             category = COALESCE($6, category),
             version = version + 1,
             updated_at = clock_timestamp()
         WHERE id = $1 AND vendor_id = $2
           AND ($7::integer IS NULL OR version = $7)",
    )
    .bind(product_id)
    .bind(vendor.vendor_id)
    .bind(req.name.as_deref().map(str::trim))
    .bind(req.summary.as_deref().map(str::trim))
    .bind(req.description.as_deref().map(str::trim))
    .bind(req.category.as_deref().map(str::trim))
    .bind(expected_version)
    .execute(&state.pool)
    .await
    .map_err(|_| ApiError::internal("failed to update product"))?;

    if updated.rows_affected() == 0 {
        return Err(ApiError::conflict(
            "VERSION_CONFLICT",
            "Product version is stale; refresh and retry.",
        ));
    }

    let detail = load_product_detail(&state.pool, product_id).await?;
    with_etag(StatusCode::OK, detail)
}

pub async fn create_price_version(
    State(state): State<AppState>,
    vendor: VendorAccount,
    Path(product_id): Path<Uuid>,
    Json(req): Json<CreatePriceVersionRequest>,
) -> Result<(StatusCode, Json<PriceVersionDto>), ApiError> {
    let mut domain_tiers = Vec::with_capacity(req.tiers.len());
    for t in &req.tiers {
        let money = Money::try_new(t.unit_price.amount, t.unit_price.currency.trim())
            .map_err(|e| ApiError::unprocessable("INVALID_TIER", e.to_string(), vec![]))?;
        domain_tiers.push(PriceTier {
            min_qty: t.min_qty,
            unit_price: money,
        });
    }
    let schedule = PriceSchedule::try_new(domain_tiers)
        .map_err(|e| ApiError::unprocessable("INVALID_PRICE_SCHEDULE", e.to_string(), vec![]))?;

    let mut tx = state
        .pool
        .begin()
        .await
        .map_err(|_| ApiError::internal("failed to begin transaction"))?;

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
            "Vendors may only modify their own products.",
        ));
    }

    let next_version: i32 = sqlx::query_scalar(
        "SELECT COALESCE(MAX(version), 0) + 1 FROM price_versions WHERE product_id = $1",
    )
    .bind(product_id)
    .fetch_one(&mut *tx)
    .await
    .map_err(|_| ApiError::internal("failed to compute next price version"))?;

    let pv_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO price_versions (id, product_id, version, state)
         VALUES ($1, $2, $3, 'draft')",
    )
    .bind(pv_id)
    .bind(product_id)
    .bind(next_version)
    .execute(&mut *tx)
    .await
    .map_err(|_| ApiError::internal("failed to insert price version"))?;

    for tier in schedule.tiers() {
        let min_qty = i32::try_from(tier.min_qty)
            .map_err(|_| ApiError::unprocessable("INVALID_TIER", "min_qty overflow", vec![]))?;
        sqlx::query(
            "INSERT INTO price_tiers (id, price_version_id, min_qty, unit_price_amount, currency)
             VALUES ($1, $2, $3, $4, $5)",
        )
        .bind(Uuid::new_v4())
        .bind(pv_id)
        .bind(min_qty)
        .bind(tier.unit_price.amount)
        .bind(tier.unit_price.currency.as_str())
        .execute(&mut *tx)
        .await
        .map_err(|_| ApiError::internal("failed to insert price tier"))?;
    }

    sqlx::query(
        "UPDATE products
         SET active_price_version_id = $2,
             version = version + 1,
             updated_at = clock_timestamp()
         WHERE id = $1",
    )
    .bind(product_id)
    .bind(pv_id)
    .execute(&mut *tx)
    .await
    .map_err(|_| ApiError::internal("failed to set active price version"))?;

    tx.commit()
        .await
        .map_err(|_| ApiError::internal("failed to commit price version"))?;

    let dto = load_price_version(&state.pool, pv_id).await?;
    Ok((StatusCode::CREATED, Json(dto)))
}

pub async fn publish_product(
    State(state): State<AppState>,
    vendor: VendorAccount,
    Path(product_id): Path<Uuid>,
) -> Result<Response, ApiError> {
    let mut tx = state
        .pool
        .begin()
        .await
        .map_err(|_| ApiError::internal("failed to begin transaction"))?;

    let product_row = sqlx::query(
        "SELECT vendor_id, active_price_version_id
         FROM products
         WHERE id = $1 AND demo_id IS NULL
         FOR UPDATE",
    )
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
            "Vendors may only publish their own products.",
        ));
    }

    let active_pv_id: Option<Uuid> = product_row
        .try_get("active_price_version_id")
        .map_err(|_| ApiError::internal("invalid product row"))?;
    let Some(pv_id) = active_pv_id else {
        return Err(ApiError::unprocessable(
            "MISSING_PRICE_VERSION",
            "Product must have a price version before publishing.",
            vec![],
        ));
    };

    let tier_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM price_tiers WHERE price_version_id = $1")
            .bind(pv_id)
            .fetch_one(&mut *tx)
            .await
            .map_err(|_| ApiError::internal("failed to count price tiers"))?;
    if tier_count == 0 {
        return Err(ApiError::unprocessable(
            "EMPTY_PRICE_TIERS",
            "Price version must have at least one tier.",
            vec![],
        ));
    }

    let pv_state: String = sqlx::query_scalar("SELECT state FROM price_versions WHERE id = $1")
        .bind(pv_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(|_| ApiError::internal("failed to read price version state"))?;

    if pv_state == "draft" {
        sqlx::query(
            "UPDATE price_versions
             SET state = 'published', published_at = clock_timestamp()
             WHERE id = $1",
        )
        .bind(pv_id)
        .execute(&mut *tx)
        .await
        .map_err(|_| ApiError::internal("failed to publish price version"))?;
    }

    sqlx::query(
        "UPDATE products
         SET state = 'published',
             version = version + 1,
             updated_at = clock_timestamp()
         WHERE id = $1",
    )
    .bind(product_id)
    .execute(&mut *tx)
    .await
    .map_err(|_| ApiError::internal("failed to publish product"))?;

    tx.commit()
        .await
        .map_err(|_| ApiError::internal("failed to commit publish"))?;

    let detail = load_product_detail(&state.pool, product_id).await?;
    with_etag(StatusCode::OK, detail)
}
