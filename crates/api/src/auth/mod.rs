pub mod guards;
pub mod password;
pub mod tokens;

use axum::extract::{FromRequestParts, State};
use axum::http::header::{HeaderMap, HeaderValue, AUTHORIZATION, COOKIE, SET_COOKIE};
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
pub const CSRF_HEADER_NAME: &str = "x-csrf-token";

fn extract_cookie(headers: &HeaderMap, name: &str) -> Option<String> {
    for cookie_header in headers.get_all(COOKIE) {
        let Ok(raw) = cookie_header.to_str() else {
            continue;
        };
        for pair in raw.split(';') {
            let trimmed = pair.trim();
            if let Some((k, v)) = trimmed.split_once('=') {
                if k.trim() == name && !v.trim().is_empty() {
                    return Some(v.trim().to_string());
                }
            }
        }
    }
    None
}

fn verify_csrf(headers: &HeaderMap) -> Result<(), ApiError> {
    let header_token = headers
        .get(CSRF_HEADER_NAME)
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|v| !v.is_empty());
    let cookie_token = extract_cookie(headers, CSRF_COOKIE_NAME);

    match (header_token, cookie_token) {
        (Some(h), Some(c)) if h == c => Ok(()),
        _ => Err(ApiError::forbidden(
            "CSRF_INVALID",
            "Invalid or missing CSRF token.",
        )),
    }
}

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
    pub demo_id: Option<Uuid>,
}

impl AuthUser {
    pub fn from_optional_headers(headers: &HeaderMap, secret: &str) -> Option<Self> {
        let token = headers
            .get(AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|h| h.strip_prefix("Bearer "))
            .map(str::trim)
            .filter(|t| !t.is_empty())?;
        let claims = decode_access_token(token, secret).ok()?;
        Some(Self {
            id: claims.sub,
            email: claims.email,
            demo_id: claims.demo_id,
        })
    }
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
        if let Some(demo_id) = claims.demo_id {
            let valid: Option<bool> = sqlx::query_scalar(
                "SELECT expires_at > clock_timestamp() FROM demo_sessions WHERE id = $1",
            )
            .bind(demo_id)
            .fetch_optional(&state.pool)
            .await
            .map_err(|_| ApiError::internal("failed to verify demo session"))?;

            if valid != Some(true) {
                return Err(ApiError::unauthorized(
                    "DEMO_EXPIRED",
                    "Demo session has expired or does not exist.",
                ));
            }
        }
        Ok(Self {
            id: claims.sub,
            email: claims.email,
            demo_id: claims.demo_id,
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
        return Err(ApiError::unauthorized(
            "UNAUTHORIZED",
            "User no longer exists.",
        ));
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

pub async fn refresh(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    verify_csrf(&headers)?;

    let raw_refresh = extract_cookie(&headers, REFRESH_COOKIE_NAME).ok_or_else(|| {
        ApiError::unauthorized("UNAUTHORIZED", "Refresh token cookie is missing.")
    })?;
    let token_hash = hash_refresh_token(&raw_refresh);

    let mut tx = state
        .pool
        .begin()
        .await
        .map_err(|_| ApiError::internal("failed to begin transaction"))?;

    let token_row = sqlx::query(
        "SELECT id, user_id, family_id,
                (revoked_at IS NOT NULL OR replaced_by IS NOT NULL) AS is_used_or_revoked,
                (expires_at <= clock_timestamp()) AS is_expired
         FROM refresh_tokens
         WHERE token_hash = $1
         FOR UPDATE",
    )
    .bind(&token_hash)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|_| ApiError::internal("failed to query refresh token"))?;

    let Some(token_row) = token_row else {
        return Err(ApiError::unauthorized(
            "UNAUTHORIZED",
            "Refresh token is invalid.",
        ));
    };

    let token_id: Uuid = token_row
        .try_get("id")
        .map_err(|_| ApiError::internal("invalid refresh token row"))?;
    let user_id: Uuid = token_row
        .try_get("user_id")
        .map_err(|_| ApiError::internal("invalid refresh token row"))?;
    let family_id: Uuid = token_row
        .try_get("family_id")
        .map_err(|_| ApiError::internal("invalid refresh token row"))?;
    let is_used_or_revoked: bool = token_row
        .try_get("is_used_or_revoked")
        .map_err(|_| ApiError::internal("invalid refresh token row"))?;
    let is_expired: bool = token_row
        .try_get("is_expired")
        .map_err(|_| ApiError::internal("invalid refresh token row"))?;

    if is_used_or_revoked {
        sqlx::query(
            "UPDATE refresh_tokens
             SET revoked_at = clock_timestamp()
             WHERE family_id = $1 AND revoked_at IS NULL",
        )
        .bind(family_id)
        .execute(&mut *tx)
        .await
        .map_err(|_| ApiError::internal("failed to revoke token family"))?;

        tx.commit()
            .await
            .map_err(|_| ApiError::internal("failed to commit family revocation"))?;

        return Err(ApiError::unauthorized(
            "REFRESH_TOKEN_REUSED",
            "Refresh token reuse detected; session family revoked.",
        ));
    }

    if is_expired {
        return Err(ApiError::unauthorized(
            "REFRESH_TOKEN_EXPIRED",
            "Refresh token has expired.",
        ));
    }

    let user_row = sqlx::query(
        "SELECT u.email, u.display_name,
                EXISTS(SELECT 1 FROM vendors v WHERE v.owner_user_id = u.id AND v.demo_id IS NULL) AS is_vendor
         FROM users u
         WHERE u.id = $1",
    )
    .bind(user_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|_| ApiError::internal("failed to query user"))?;

    let Some(user_row) = user_row else {
        return Err(ApiError::unauthorized("UNAUTHORIZED", "User not found."));
    };

    let email: String = user_row
        .try_get("email")
        .map_err(|_| ApiError::internal("invalid user row"))?;
    let display_name: String = user_row
        .try_get("display_name")
        .map_err(|_| ApiError::internal("invalid user row"))?;
    let is_vendor: bool = user_row
        .try_get("is_vendor")
        .map_err(|_| ApiError::internal("invalid user row"))?;

    let new_refresh_id = Uuid::new_v4();
    let new_raw_refresh = generate_opaque_token();
    let new_refresh_hash = hash_refresh_token(&new_raw_refresh);
    let new_csrf = generate_opaque_token();

    sqlx::query(
        "INSERT INTO refresh_tokens (id, user_id, family_id, token_hash, expires_at)
         VALUES ($1, $2, $3, $4, clock_timestamp() + ($5 * INTERVAL '1 second'))",
    )
    .bind(new_refresh_id)
    .bind(user_id)
    .bind(family_id)
    .bind(&new_refresh_hash)
    .bind(state.config.refresh_token_ttl_seconds)
    .execute(&mut *tx)
    .await
    .map_err(|_| ApiError::internal("failed to insert rotated refresh token"))?;

    sqlx::query(
        "UPDATE refresh_tokens
         SET revoked_at = clock_timestamp(), replaced_by = $2
         WHERE id = $1",
    )
    .bind(token_id)
    .bind(new_refresh_id)
    .execute(&mut *tx)
    .await
    .map_err(|_| ApiError::internal("failed to mark old refresh token replaced"))?;

    tx.commit()
        .await
        .map_err(|_| ApiError::internal("failed to commit refresh rotation"))?;

    let access_token = issue_access_token(
        user_id,
        &email,
        &state.config.jwt_secret,
        state.config.access_token_ttl_seconds,
    )?;

    build_auth_response(
        StatusCode::OK,
        &new_raw_refresh,
        state.config.refresh_token_ttl_seconds,
        &new_csrf.clone(),
        AuthTokenResponse {
            access_token,
            token_type: "Bearer",
            expires_in_seconds: state.config.access_token_ttl_seconds,
            csrf_token: new_csrf,
            user: UserProfile {
                id: user_id,
                email,
                display_name,
                is_vendor,
            },
        },
    )
}

pub async fn logout(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    verify_csrf(&headers)?;

    let raw_refresh = extract_cookie(&headers, REFRESH_COOKIE_NAME).ok_or_else(|| {
        ApiError::unauthorized("UNAUTHORIZED", "Refresh token cookie is missing.")
    })?;
    let token_hash = hash_refresh_token(&raw_refresh);

    sqlx::query(
        "UPDATE refresh_tokens
         SET revoked_at = clock_timestamp()
         WHERE family_id = (SELECT family_id FROM refresh_tokens WHERE token_hash = $1)
           AND revoked_at IS NULL",
    )
    .bind(&token_hash)
    .execute(&state.pool)
    .await
    .map_err(|_| ApiError::internal("failed to revoke refresh token family"))?;

    let mut resp_headers = HeaderMap::new();
    let clear_refresh =
        format!("{REFRESH_COOKIE_NAME}=; HttpOnly; SameSite=Lax; Path=/api/v1/auth; Max-Age=0");
    let clear_csrf = format!("{CSRF_COOKIE_NAME}=; SameSite=Lax; Path=/api/v1/auth; Max-Age=0");
    resp_headers.append(
        SET_COOKIE,
        HeaderValue::from_str(&clear_refresh)
            .map_err(|_| ApiError::internal("invalid clear refresh cookie"))?,
    );
    resp_headers.append(
        SET_COOKIE,
        HeaderValue::from_str(&clear_csrf)
            .map_err(|_| ApiError::internal("invalid clear csrf cookie"))?,
    );

    Ok((StatusCode::NO_CONTENT, resp_headers).into_response())
}
