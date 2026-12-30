pub mod audit;
pub mod auth;
pub mod catalog;
pub mod checkout;
pub mod config;
pub mod crates;
pub mod demo;
pub mod error;
pub mod idempotency;
pub mod inventory;
pub mod licenses;
pub mod middleware;
pub mod rate_limit;
pub mod realtime;
pub mod state;

use axum::extract::State;
use axum::http::StatusCode;
use axum::middleware::{from_fn, from_fn_with_state};
use axum::routing::{get, post};
use axum::Json;
use axum::Router;
use serde::Serialize;

use crate::middleware::request_id_middleware;
use crate::rate_limit::auth_rate_limit_middleware;
use crate::state::AppState;

#[derive(Serialize)]
struct HealthResponse {
    status: &'static str,
}

#[derive(Serialize)]
struct ReadyResponse {
    status: &'static str,
    database: &'static str,
}

async fn health() -> Json<HealthResponse> {
    Json(HealthResponse { status: "ok" })
}

async fn ready(State(state): State<AppState>) -> (StatusCode, Json<ReadyResponse>) {
    match sqlx::query_scalar::<_, i32>("SELECT 1")
        .fetch_one(&state.pool)
        .await
    {
        Ok(_) => (
            StatusCode::OK,
            Json(ReadyResponse {
                status: "ready",
                database: "ok",
            }),
        ),
        Err(_) => (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(ReadyResponse {
                status: "not_ready",
                database: "error",
            }),
        ),
    }
}

pub fn build_router(state: AppState) -> Router {
    let auth_routes = Router::new()
        .route("/api/v1/auth/register", post(auth::register))
        .route("/api/v1/auth/login", post(auth::login))
        .route("/api/v1/auth/refresh", post(auth::refresh))
        .route("/api/v1/auth/logout", post(auth::logout))
        .route("/api/v1/auth/csrf", get(auth::csrf))
        .route("/api/v1/auth/me", get(auth::me))
        .layer(from_fn_with_state(
            state.clone(),
            auth_rate_limit_middleware,
        ));

    Router::new()
        .route("/health", get(health))
        .route("/ready", get(ready))
        .route(
            "/api/v1/catalog/products",
            get(catalog::public::list_public_products),
        )
        .route(
            "/api/v1/catalog/products/{productId}",
            get(catalog::public::get_public_product),
        )
        .route("/api/v1/search", get(catalog::search::search_products))
        .route(
            "/api/v1/vendor/products",
            get(catalog::vendor::list_vendor_products).post(catalog::vendor::create_product),
        )
        .route(
            "/api/v1/vendor/products/{productId}",
            axum::routing::patch(catalog::vendor::update_product),
        )
        .route(
            "/api/v1/vendor/products/{productId}/price-versions",
            post(catalog::vendor::create_price_version),
        )
        .route(
            "/api/v1/vendor/products/{productId}/publish",
            post(catalog::vendor::publish_product),
        )
        .route(
            "/api/v1/vendor/products/{productId}/keys",
            post(inventory::upload_keys),
        )
        .route(
            "/api/v1/vendor/products/{productId}/inventory",
            get(inventory::get_inventory),
        )
        .route(
            "/api/v1/vendor/products/{productId}/inventory/ledger",
            get(inventory::list_inventory_ledger),
        )
        .route("/api/v1/checkout/solo", post(checkout::solo_checkout))
        .route(
            "/api/v1/crates",
            get(crates::list_crates).post(crates::create_crate),
        )
        .route(
            "/api/v1/crates/code/{code}",
            get(crates::preview_crate_by_code),
        )
        .route("/api/v1/crates/{crateId}", get(crates::get_crate_detail))
        .route(
            "/api/v1/crates/{crateId}/audit",
            get(audit::list_crate_audit_events),
        )
        .route(
            "/api/v1/crates/{crateId}/join",
            post(crates::seats::join_crate),
        )
        .route(
            "/api/v1/crates/{crateId}/cancel",
            post(crates::seats::cancel_crate),
        )
        .route(
            "/api/v1/crates/{crateId}/seats/me",
            axum::routing::delete(crates::seats::leave_seat),
        )
        .route(
            "/api/v1/events/crates/{crateId}",
            get(realtime::stream_crate_events),
        )
        .route("/api/v1/demo/sessions", post(demo::create_demo_session))
        .route(
            "/api/v1/demo/sessions/{demoId}/personas/switch",
            post(demo::switch_demo_persona),
        )
        .route(
            "/api/v1/demo/sessions/{demoId}/scenarios/{scenario}",
            post(demo::scenarios::run_demo_scenario),
        )
        .route("/api/v1/checkout/orders", get(checkout::list_orders))
        .route(
            "/api/v1/checkout/orders/{orderId}",
            get(checkout::get_order),
        )
        .route(
            "/api/v1/checkout/webhooks/psp",
            post(checkout::webhooks::psp_webhook),
        )
        .route("/api/v1/licenses", get(licenses::list_owned_licenses))
        .route("/api/v1/licenses/verify", get(licenses::verify_license))
        .route(
            "/api/v1/licenses/{licenseId}",
            get(licenses::get_owned_license),
        )
        .merge(auth_routes)
        .layer(from_fn(request_id_middleware))
        .with_state(state)
}
