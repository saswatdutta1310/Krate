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
        .route("/api/v1/auth/login", post(auth::login))
        .route("/api/v1/auth/refresh", post(auth::refresh))
        .route("/api/v1/auth/logout", post(auth::logout))
        .route("/api/v1/auth/csrf", get(auth::csrf))
        .route("/api/v1/auth/me", get(auth::me))
        .layer(from_fn(request_id_middleware))
        .with_state(state)
}
