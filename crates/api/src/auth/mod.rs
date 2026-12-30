pub mod password;
pub mod tokens;

use axum::extract::{FromRequestParts, State};
use axum::http::header::{HeaderMap, HeaderValue, AUTHORIZATION, SET_COOKIE};
use axum::http::request::Parts;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::{Deserialize, Serialize};
use sqlx::Row;
use uuid::Uuid;

use crate::error::{ApiError, FieldError};
use crate::state::AppState;

use self::password::{hash_password, verify_password};
use self::tokens::{
    decode_access_token, generate_opaque_token, hash_refresh_token, issue_access_token,
};

pub const REFRESH_COOKIE_NAME: &str = "refresh_token";
pub const CSRF_COOKIE_NAME: &str = "csrf_token";

#[derive(Debug, Deserialize)]
pub struct RegisterRequest {
    pub email: String,
    pub password: String,
    pub display_name: String,
}

#[derive(Debug, Deserialize)]
pub struct LoginRequest {
    pub email: String,
    pub password: String,
}

#[derive(Debug, Serialize)]
pub struct CsrfResponse {
    pub csrf_token: String,
}

#[derive(Debug, Clone)]
pub struct AuthUser {
    pub id: Uuid,
    pub email: String,
}

impl FromRequestParts<AppState> for AuthUser {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let header_val = parts
            .headers
            .get(AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .ok_or_else(|| {
                ApiError::unauthorized("UNAUTHORIZED", "Access token is missing or expired.")
            })?;

        let token = header_val
            .strip_prefix("Bearer ")
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .ok_or_else(|| {
                ApiError::unauthorized("UNAUTHORIZED", "Invalid authorization header.")
            })?;

        let claims = decode_access_token(token, &state.config.jwt_secret)?;
        Ok(Self {
            id: claims.sub,
            email: claims.email,
        })
    }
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

pub async fn login(
    State(state): State<AppState>,
    Json(req): Json<LoginRequest>,
) -> Result<Response, ApiError> {
    let email = req.email.trim().to_ascii_lowercase();
    if email.is_empty() || req.password.is_empty() {
        return Err(ApiError::unprocessable(
            "VALIDATION_ERROR",
            "Email and password are required.",
            vec![],
        ));
    }

    let row = sqlx::query(
        "SELECT u.id, u.email, u.password_hash, u.display_name,
                EXISTS(SELECT 1 FROM vendors v WHERE v.owner_user_id = u.id AND v.demo_id IS NULL) AS is_vendor
         FROM users u
         WHERE u.demo_id IS NULL AND u.email = $1",
    )
    .bind(&email)
    .fetch_optional(&state.pool)
    .await
    .map_err(|_| ApiError::internal("failed to query user"))?;

    let Some(row) = row else {
        return Err(ApiError::unauthorized(
            "INVALID_CREDENTIALS",
            "Invalid email or password.",
        ));
    };

    let password_hash: String = row
        .try_get("password_hash")
        .map_err(|_| ApiError::internal("invalid user row"))?;
    if !verify_password(&req.password, &password_hash)? {
        return Err(ApiError::unauthorized(
            "INVALID_CREDENTIALS",
            "Invalid email or password.",
        ));
    }

    let user_id: Uuid = row
        .try_get("id")
        .map_err(|_| ApiError::internal("invalid user row"))?;
    let display_name: String = row
        .try_get("display_name")
        .map_err(|_| ApiError::internal("invalid user row"))?;
    let is_vendor: bool = row
        .try_get("is_vendor")
        .map_err(|_| ApiError::internal("invalid user row"))?;

    let family_id = Uuid::new_v4();
    let refresh_id = Uuid::new_v4();
    let raw_refresh = generate_opaque_token();
    let refresh_hash = hash_refresh_token(&raw_refresh);
    let csrf_token = generate_opaque_token();

    sqlx::query(
        "INSERT INTO refresh_tokens (id, user_id, family_id, token_hash, expires_at)
         VALUES ($1, $2, $3, $4, clock_timestamp() + ($5 * INTERVAL '1 second'))",
    )
    .bind(refresh_id)
    .bind(user_id)
    .bind(family_id)
    .bind(&refresh_hash)
    .bind(state.config.refresh_token_ttl_seconds)
    .execute(&state.pool)
    .await
    .map_err(|_| ApiError::internal("failed to store refresh token"))?;

    let access_token = issue_access_token(
        user_id,
        &email,
        &state.config.jwt_secret,
        state.config.access_token_ttl_seconds,
    )?;

    build_auth_response(
        StatusCode::OK,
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
                is_vendor,
            },
        },
    )
}

pub async fn csrf(State(state): State<AppState>) -> Result<Response, ApiError> {
    let csrf_token = generate_opaque_token();
    let mut headers = HeaderMap::new();
    let csrf_cookie = format!(
        "{CSRF_COOKIE_NAME}={csrf_token}; SameSite=Lax; Path=/api/v1/auth; Max-Age={}",
        state.config.refresh_token_ttl_seconds
    );
    headers.insert(
        SET_COOKIE,
        HeaderValue::from_str(&csrf_cookie)
            .map_err(|_| ApiError::internal("invalid csrf cookie"))?,
    );
    Ok((StatusCode::OK, headers, Json(CsrfResponse { csrf_token })).into_response())
}

pub async fn me(
    State(state): State<AppState>,
    auth_user: AuthUser,
) -> Result<Json<UserProfile>, ApiError> {
    let row = sqlx::query(
        "SELECT u.id, u.email, u.display_name,
                EXISTS(SELECT 1 FROM vendors v WHERE v.owner_user_id = u.id AND v.demo_id IS NULL) AS is_vendor
         FROM users u
         WHERE u.id = $1",
    )
    .bind(auth_user.id)
    .fetch_optional(&state.pool)
    .await
    .map_err(|_| ApiError::internal("failed to load user profile"))?;

    let Some(row) = row else {
        return Err(ApiError::unauthorized("UNAUTHORIZED", "User no longer exists."));
    };

    Ok(Json(UserProfile {
        id: row
            .try_get("id")
            .map_err(|_| ApiError::internal("invalid user row"))?,
        email: row
            .try_get("email")
            .map_err(|_| ApiError::internal("invalid user row"))?,
        display_name: row
            .try_get("display_name")
            .map_err(|_| ApiError::internal("invalid user row"))?,
        is_vendor: row
            .try_get("is_vendor")
            .map_err(|_| ApiError::internal("invalid user row"))?,
    }))
}
