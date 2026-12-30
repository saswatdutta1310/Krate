pub mod auth;
pub mod config;
pub mod error;
pub mod middleware;
pub mod state;

use axum::middleware::from_fn;
use axum::routing::{get, post};
use axum::Json;
use axum::Router;
use serde::Serialize;

use crate::middleware::request_id_middleware;
use crate::state::AppState;

#[derive(Serialize)]
struct HealthResponse {
    status: &'static str,
}

async fn health() -> Json<HealthResponse> {
    Json(HealthResponse { status: "ok" })
}

pub fn build_router(state: AppState) -> Router {
    Router::new()
        .route("/health", get(health))
        .route("/api/v1/auth/register", post(auth::register))
        .layer(from_fn(request_id_middleware))
        .with_state(state)
}
