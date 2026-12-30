use axum::extract::FromRequestParts;
use axum::http::request::Parts;
use sqlx::{PgPool, Row};
use uuid::Uuid;

use crate::auth::AuthUser;
use crate::error::ApiError;
use crate::state::AppState;

#[derive(Debug, Clone)]
pub struct VendorAccount {
    pub vendor_id: Uuid,
    pub user: AuthUser,
}

impl FromRequestParts<AppState> for VendorAccount {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let user = AuthUser::from_request_parts(parts, state).await?;
        let row = sqlx::query(
            "SELECT id FROM vendors WHERE owner_user_id = $1 AND demo_id IS NULL LIMIT 1",
        )
        .bind(user.id)
        .fetch_optional(&state.pool)
        .await
        .map_err(|_| ApiError::internal("failed to verify vendor ownership"))?;

        let Some(row) = row else {
            return Err(ApiError::forbidden(
                "VENDOR_REQUIRED",
                "Vendor account is required for this operation.",
            ));
        };

        let vendor_id: Uuid = row
            .try_get("id")
            .map_err(|_| ApiError::internal("invalid vendor row"))?;
        Ok(Self { vendor_id, user })
    }
}

pub async fn require_crate_host(
    pool: &PgPool,
    crate_id: Uuid,
    user_id: Uuid,
) -> Result<(), ApiError> {
    let row = sqlx::query("SELECT host_id FROM crates WHERE id = $1")
        .bind(crate_id)
        .fetch_optional(pool)
        .await
        .map_err(|_| ApiError::internal("failed to query crate host"))?;

    let Some(row) = row else {
        return Err(ApiError::bad_request("CRATE_NOT_FOUND", "Crate not found."));
    };

    let host_id: Uuid = row
        .try_get("host_id")
        .map_err(|_| ApiError::internal("invalid crate row"))?;
    if host_id != user_id {
        return Err(ApiError::forbidden(
            "HOST_REQUIRED",
            "Only the crate host may perform this action.",
        ));
    }
    Ok(())
}

pub async fn require_order_owner(
    pool: &PgPool,
    order_id: Uuid,
    user_id: Uuid,
) -> Result<(), ApiError> {
    let row = sqlx::query("SELECT user_id FROM orders WHERE id = $1")
        .bind(order_id)
        .fetch_optional(pool)
        .await
        .map_err(|_| ApiError::internal("failed to query order owner"))?;

    let Some(row) = row else {
        return Err(ApiError::bad_request("ORDER_NOT_FOUND", "Order not found."));
    };

    let owner_id: Uuid = row
        .try_get("user_id")
        .map_err(|_| ApiError::internal("invalid order row"))?;
    if owner_id != user_id {
        return Err(ApiError::forbidden(
            "FORBIDDEN",
            "You do not have access to this order.",
        ));
    }
    Ok(())
}
