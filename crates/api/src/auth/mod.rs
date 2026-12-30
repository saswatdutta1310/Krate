pub mod password;
pub mod tokens;

use axum::extract::State;
use axum::http::header::{HeaderMap, HeaderValue, SET_COOKIE};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::{ApiError, FieldError};
use crate::state::AppState;

use self::password::hash_password;
use self::tokens::{generate_opaque_token, hash_refresh_token, issue_access_token};

pub const REFRESH_COOKIE_NAME: &str = "refresh_token";
pub const CSRF_COOKIE_NAME: &str = "csrf_token";

#[derive(Debug, Deserialize)]
pub struct RegisterRequest {
    pub email: String,
    pub password: String,
    pub display_name: String,
}

#[derive(Debug, Serialize)]
pub struct UserProfile {
    pub id: Uuid,
    pub email: String,
    pub display_name: String,
    pub is_vendor: bool,
}

#[derive(Debug, Serialize)]
pub struct AuthTokenResponse {
    pub access_token: String,
    pub token_type: &'static str,
    pub expires_in_seconds: i64,
    pub csrf_token: String,
    pub user: UserProfile,
}

pub fn build_auth_response(
    status: StatusCode,
    refresh_token: &str,
    refresh_ttl_seconds: i64,
    csrf_token: &str,
    payload: AuthTokenResponse,
) -> Result<Response, ApiError> {
    let mut headers = HeaderMap::new();
    let refresh_cookie = format!(
        "{REFRESH_COOKIE_NAME}={refresh_token}; HttpOnly; SameSite=Lax; Path=/api/v1/auth; Max-Age={refresh_ttl_seconds}"
    );
    let csrf_cookie = format!(
        "{CSRF_COOKIE_NAME}={csrf_token}; SameSite=Lax; Path=/api/v1/auth; Max-Age={refresh_ttl_seconds}"
    );

    headers.append(
        SET_COOKIE,
        HeaderValue::from_str(&refresh_cookie)
            .map_err(|_| ApiError::internal("invalid refresh cookie"))?,
    );
    headers.append(
        SET_COOKIE,
        HeaderValue::from_str(&csrf_cookie)
            .map_err(|_| ApiError::internal("invalid csrf cookie"))?,
    );

    Ok((status, headers, Json(payload)).into_response())
}

fn validate_register_input(req: &RegisterRequest) -> Result<(), ApiError> {
    let mut errors = Vec::new();
    let email = req.email.trim();
    if !email.contains('@') || email.len() < 3 {
        errors.push(FieldError {
            field: "email".into(),
            message: "must be a valid email address".into(),
        });
    }
    if req.password.len() < 12 || req.password.len() > 128 {
        errors.push(FieldError {
            field: "password".into(),
            message: "must be between 12 and 128 characters".into(),
        });
    }
    let display_name = req.display_name.trim();
    if display_name.is_empty() || display_name.len() > 80 {
        errors.push(FieldError {
            field: "display_name".into(),
            message: "must be between 1 and 80 characters".into(),
        });
    }
    if !errors.is_empty() {
        return Err(ApiError::unprocessable(
            "VALIDATION_ERROR",
            "Registration input failed validation.",
            errors,
        ));
    }
    Ok(())
}

pub async fn register(
    State(state): State<AppState>,
    Json(req): Json<RegisterRequest>,
) -> Result<Response, ApiError> {
    validate_register_input(&req)?;
    let email = req.email.trim().to_ascii_lowercase();
    let display_name = req.display_name.trim().to_string();
    let password_hash = hash_password(&req.password)?;

    let user_id = Uuid::new_v4();
    let family_id = Uuid::new_v4();
    let refresh_id = Uuid::new_v4();
    let raw_refresh = generate_opaque_token();
    let refresh_hash = hash_refresh_token(&raw_refresh);
    let csrf_token = generate_opaque_token();

    let mut tx = state
        .pool
        .begin()
        .await
        .map_err(|_| ApiError::internal("failed to begin transaction"))?;

    let insert_user = sqlx::query(
        "INSERT INTO users (id, demo_id, email, password_hash, display_name)
         VALUES ($1, NULL, $2, $3, $4)",
    )
    .bind(user_id)
    .bind(&email)
    .bind(&password_hash)
    .bind(&display_name)
    .execute(&mut *tx)
    .await;

    if let Err(err) = insert_user {
        if let sqlx::Error::Database(db_err) = &err {
            if db_err.code().as_deref() == Some("23505") {
                return Err(ApiError::conflict(
                    "EMAIL_EXISTS",
                    "An account with this email already exists.",
                ));
            }
        }
        return Err(ApiError::internal("failed to create user"));
    }

    sqlx::query(
        "INSERT INTO refresh_tokens (id, user_id, family_id, token_hash, expires_at)
         VALUES ($1, $2, $3, $4, clock_timestamp() + ($5 * INTERVAL '1 second'))",
    )
    .bind(refresh_id)
    .bind(user_id)
    .bind(family_id)
    .bind(&refresh_hash)
    .bind(state.config.refresh_token_ttl_seconds)
    .execute(&mut *tx)
    .await
    .map_err(|_| ApiError::internal("failed to store refresh token"))?;

    tx.commit()
        .await
        .map_err(|_| ApiError::internal("failed to commit registration"))?;

    let access_token = issue_access_token(
        user_id,
        &email,
        &state.config.jwt_secret,
        state.config.access_token_ttl_seconds,
    )?;

    build_auth_response(
        StatusCode::CREATED,
        &raw_refresh,
        state.config.refresh_token_ttl_seconds,
        &csrf_token.clone(),
        AuthTokenResponse {
            access_token,
            token_type: "Bearer",
            expires_in_seconds: state.config.access_token_ttl_seconds,
            csrf_token,
            user: UserProfile {
                id: user_id,
                email,
                display_name,
                is_vendor: false,
            },
        },
    )
}
