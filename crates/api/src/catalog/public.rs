use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::Json;
use serde::Deserialize;
use sqlx::{PgPool, Row};
use uuid::Uuid;

use crate::auth::AuthUser;
use crate::error::ApiError;
use crate::state::AppState;

use super::vendor::{load_price_version, load_product_detail};
use super::{PageInfoDto, ProductDetailDto, ProductPageDto, ProductSummaryDto};

#[derive(Debug, Deserialize)]
pub struct CatalogListQuery {
    pub cursor: Option<String>,
    pub limit: Option<i64>,
    pub category: Option<String>,
    pub vendor_id: Option<Uuid>,
}

async fn build_product_page(
    pool: &PgPool,
    rows: Vec<sqlx::postgres::PgRow>,
    limit: i64,
) -> Result<ProductPageDto, ApiError> {
    let has_more = rows.len() as i64 > limit;
    let mut items = Vec::new();
    for row in rows.into_iter().take(limit as usize) {
        let pv_id: Option<Uuid> = row
            .try_get("active_price_version_id")
            .map_err(|_| ApiError::internal("invalid product row"))?;
        let active_price_version = match pv_id {
            Some(id) => Some(load_price_version(pool, id).await?),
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

    Ok(ProductPageDto {
        items,
        page: PageInfoDto {
            next_cursor,
            has_more,
        },
    })
}

pub async fn list_public_products(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<CatalogListQuery>,
) -> Result<Json<ProductPageDto>, ApiError> {
    let demo_id =
        AuthUser::from_optional_headers(&headers, &state.config.jwt_secret).and_then(|u| u.demo_id);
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
         WHERE p.state = 'published' AND p.demo_id IS NOT DISTINCT FROM $5
           AND ($1::text IS NULL OR p.category = $1)
           AND ($2::uuid IS NULL OR p.vendor_id = $2)
           AND ($3::uuid IS NULL OR p.id > $3)
         ORDER BY p.id ASC
         LIMIT $4",
    )
    .bind(query.category.as_deref().map(str::trim))
    .bind(query.vendor_id)
    .bind(cursor_id)
    .bind(limit + 1)
    .bind(demo_id)
    .fetch_all(&state.pool)
    .await
    .map_err(|_| ApiError::internal("failed to list public products"))?;

    let page = build_product_page(&state.pool, rows, limit).await?;
    Ok(Json(page))
}

pub async fn get_public_product(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(product_id): Path<Uuid>,
) -> Result<Json<ProductDetailDto>, ApiError> {
    let demo_id =
        AuthUser::from_optional_headers(&headers, &state.config.jwt_secret).and_then(|u| u.demo_id);
    let product_demo_id: Option<Uuid> =
        sqlx::query_scalar("SELECT demo_id FROM products WHERE id = $1")
            .bind(product_id)
            .fetch_optional(&state.pool)
            .await
            .map_err(|_| ApiError::internal("failed to check product scope"))?
            .flatten();
    if product_demo_id != demo_id {
        return Err(ApiError::not_found(
            "PRODUCT_NOT_FOUND",
            "Product not found.",
        ));
    }
    let detail = load_product_detail(&state.pool, product_id).await?;
    if detail.state != "published" {
        return Err(ApiError::not_found(
            "PRODUCT_NOT_FOUND",
            "Product not found.",
        ));
    }
    Ok(Json(detail))
}
