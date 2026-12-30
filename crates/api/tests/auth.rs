use api::auth::guards::{require_crate_host, VendorAccount};
use api::auth::tokens::issue_access_token;
use api::build_router;
use api::config::Config;
use api::state::AppState;
use axum::body::Body;
use axum::extract::FromRequestParts;
use axum::http::header::{AUTHORIZATION, CONTENT_TYPE, COOKIE, RETRY_AFTER, SET_COOKIE};
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use sqlx::postgres::PgPoolOptions;
use sqlx::PgPool;
use tower::ServiceExt;
use uuid::Uuid;

async fn setup_state(
    access_ttl: i64,
    refresh_ttl: i64,
    rate_limit: usize,
) -> Option<(PgPool, AppState)> {
    let Ok(url) = std::env::var("DATABASE_URL") else {
        eprintln!("DATABASE_URL not set; skipping auth integration tests");
        return None;
    };
    let pool = PgPoolOptions::new()
        .max_connections(5)
        .connect(&url)
        .await
        .expect("connect to DATABASE_URL");

    sqlx::migrate!("../../migrations")
        .run(&pool)
        .await
        .expect("run migrations");

    let mut config = Config::from_env().expect("config");
    config.access_token_ttl_seconds = access_ttl;
    config.refresh_token_ttl_seconds = refresh_ttl;
    config.auth_rate_limit_per_minute = rate_limit;
    config.jwt_secret = "test-jwt-secret-for-auth-tests".to_string();

    let state = AppState::new(pool.clone(), config);
    Some((pool, state))
}

fn extract_set_cookie(headers: &axum::http::HeaderMap, name: &str) -> Option<String> {
    for val in headers.get_all(SET_COOKIE) {
        let s = val.to_str().ok()?;
        let first = s.split(';').next()?.trim();
        if let Some((k, v)) = first.split_once('=') {
            if k == name {
                return Some(v.to_string());
            }
        }
    }
    None
}

async fn body_json(resp: axum::response::Response) -> Value {
    let bytes = resp.into_body().collect().await.expect("body").to_bytes();
    if bytes.is_empty() {
        return Value::Null;
    }
    serde_json::from_slice(&bytes).expect("json body")
}

#[tokio::test]
async fn register_login_me_and_request_id() {
    let Some((_, state)) = setup_state(900, 3600, 50).await else {
        return;
    };
    let app = build_router(state);
    let email = format!("auth-{}@example.com", Uuid::new_v4());

    let reg_req = Request::builder()
        .method("POST")
        .uri("/api/v1/auth/register")
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(
            json!({
                "email": email,
                "password": "correct-horse-battery-staple",
                "display_name": "Maya Lin"
            })
            .to_string(),
        ))
        .expect("req");

    let reg_resp = app.clone().oneshot(reg_req).await.expect("resp");
    assert_eq!(reg_resp.status(), StatusCode::CREATED);
    assert!(reg_resp.headers().contains_key("x-request-id"));
    let refresh_cookie = extract_set_cookie(reg_resp.headers(), "refresh_token");
    assert!(refresh_cookie.is_some());

    let login_req = Request::builder()
        .method("POST")
        .uri("/api/v1/auth/login")
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(
            json!({
                "email": email,
                "password": "correct-horse-battery-staple"
            })
            .to_string(),
        ))
        .expect("req");

    let login_resp = app.clone().oneshot(login_req).await.expect("resp");
    assert_eq!(login_resp.status(), StatusCode::OK);
    let login_body = body_json(login_resp).await;
    let access_token = login_body["access_token"].as_str().expect("access_token");

    let me_req = Request::builder()
        .method("GET")
        .uri("/api/v1/auth/me")
        .header(AUTHORIZATION, format!("Bearer {access_token}"))
        .body(Body::empty())
        .expect("req");

    let me_resp = app.oneshot(me_req).await.expect("resp");
    assert_eq!(me_resp.status(), StatusCode::OK);
    let me_body = body_json(me_resp).await;
    assert_eq!(me_body["email"], email);
}

#[tokio::test]
async fn refresh_rotation_and_reuse_revokes_family() {
    let Some((_, state)) = setup_state(900, 3600, 50).await else {
        return;
    };
    let app = build_router(state);
    let email = format!("reuse-{}@example.com", Uuid::new_v4());

    let reg_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/auth/register")
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "email": email,
                        "password": "correct-horse-battery-staple",
                        "display_name": "Reuse Tester"
                    })
                    .to_string(),
                ))
                .expect("req"),
        )
        .await
        .expect("resp");

    let refresh_1 = extract_set_cookie(reg_resp.headers(), "refresh_token").expect("r1");
    let csrf_1 = extract_set_cookie(reg_resp.headers(), "csrf_token").expect("c1");

    let rotate_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/auth/refresh")
                .header(
                    COOKIE,
                    format!("refresh_token={refresh_1}; csrf_token={csrf_1}"),
                )
                .header("x-csrf-token", &csrf_1)
                .body(Body::empty())
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(rotate_resp.status(), StatusCode::OK);

    let refresh_2 = extract_set_cookie(rotate_resp.headers(), "refresh_token").expect("r2");
    let csrf_2 = extract_set_cookie(rotate_resp.headers(), "csrf_token").expect("c2");
    assert_ne!(refresh_1, refresh_2);

    // Replay the already-rotated refresh_1 token -> triggers family revocation.
    let replay_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/auth/refresh")
                .header(
                    COOKIE,
                    format!("refresh_token={refresh_1}; csrf_token={csrf_1}"),
                )
                .header("x-csrf-token", &csrf_1)
                .body(Body::empty())
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(replay_resp.status(), StatusCode::UNAUTHORIZED);
    let replay_body = body_json(replay_resp).await;
    assert_eq!(replay_body["code"], "REFRESH_TOKEN_REUSED");

    // Even the newest token refresh_2 in the family is now revoked.
    let post_reuse_resp = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/auth/refresh")
                .header(
                    COOKIE,
                    format!("refresh_token={refresh_2}; csrf_token={csrf_2}"),
                )
                .header("x-csrf-token", &csrf_2)
                .body(Body::empty())
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(post_reuse_resp.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn expired_access_and_refresh_tokens_are_rejected() {
    let Some((pool, state)) = setup_state(900, 3600, 50).await else {
        return;
    };
    let app = build_router(state.clone());
    let email = format!("expired-{}@example.com", Uuid::new_v4());

    let expired_jwt =
        issue_access_token(Uuid::new_v4(), &email, &state.config.jwt_secret, -10).expect("jwt");
    let me_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/api/v1/auth/me")
                .header(AUTHORIZATION, format!("Bearer {expired_jwt}"))
                .body(Body::empty())
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(me_resp.status(), StatusCode::UNAUTHORIZED);

    let reg_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/auth/register")
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "email": email,
                        "password": "correct-horse-battery-staple",
                        "display_name": "Expired Tester"
                    })
                    .to_string(),
                ))
                .expect("req"),
        )
        .await
        .expect("resp");
    let refresh_1 = extract_set_cookie(reg_resp.headers(), "refresh_token").expect("r1");
    let csrf_1 = extract_set_cookie(reg_resp.headers(), "csrf_token").expect("c1");
    let reg_body = body_json(reg_resp).await;
    let user_id = Uuid::parse_str(reg_body["user"]["id"].as_str().expect("id")).expect("uuid");

    sqlx::query("UPDATE refresh_tokens SET expires_at = created_at + INTERVAL '1 millisecond' WHERE user_id = $1")
        .bind(user_id)
        .execute(&pool)
        .await
        .expect("expire refresh token");
    tokio::time::sleep(std::time::Duration::from_millis(20)).await;

    let refresh_resp = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/auth/refresh")
                .header(
                    COOKIE,
                    format!("refresh_token={refresh_1}; csrf_token={csrf_1}"),
                )
                .header("x-csrf-token", &csrf_1)
                .body(Body::empty())
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(refresh_resp.status(), StatusCode::UNAUTHORIZED);
    let body = body_json(refresh_resp).await;
    assert_eq!(body["code"], "REFRESH_TOKEN_EXPIRED");
}

#[tokio::test]
async fn csrf_rejection_on_refresh_and_logout() {
    let Some((_, state)) = setup_state(900, 3600, 50).await else {
        return;
    };
    let app = build_router(state);
    let email = format!("csrf-{}@example.com", Uuid::new_v4());

    let reg_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/auth/register")
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "email": email,
                        "password": "correct-horse-battery-staple",
                        "display_name": "CSRF Tester"
                    })
                    .to_string(),
                ))
                .expect("req"),
        )
        .await
        .expect("resp");
    let refresh_1 = extract_set_cookie(reg_resp.headers(), "refresh_token").expect("r1");
    let csrf_1 = extract_set_cookie(reg_resp.headers(), "csrf_token").expect("c1");

    let bad_refresh = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/auth/refresh")
                .header(
                    COOKIE,
                    format!("refresh_token={refresh_1}; csrf_token={csrf_1}"),
                )
                .header("x-csrf-token", "wrong-csrf")
                .body(Body::empty())
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(bad_refresh.status(), StatusCode::FORBIDDEN);

    let bad_logout = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/auth/logout")
                .header(
                    COOKIE,
                    format!("refresh_token={refresh_1}; csrf_token={csrf_1}"),
                )
                .body(Body::empty())
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(bad_logout.status(), StatusCode::FORBIDDEN);

    let ok_logout = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/auth/logout")
                .header(
                    COOKIE,
                    format!("refresh_token={refresh_1}; csrf_token={csrf_1}"),
                )
                .header("x-csrf-token", &csrf_1)
                .body(Body::empty())
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(ok_logout.status(), StatusCode::NO_CONTENT);

    let post_logout_refresh = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/auth/refresh")
                .header(
                    COOKIE,
                    format!("refresh_token={refresh_1}; csrf_token={csrf_1}"),
                )
                .header("x-csrf-token", &csrf_1)
                .body(Body::empty())
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(post_logout_refresh.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn cross_user_access_and_rate_limit() {
    let Some((pool, state)) = setup_state(900, 3600, 2).await else {
        return;
    };
    let app = build_router(state.clone());

    let host_email = format!("host-{}@example.com", Uuid::new_v4());
    let other_email = format!("other-{}@example.com", Uuid::new_v4());

    let host_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/auth/register")
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "email": host_email,
                        "password": "correct-horse-battery-staple",
                        "display_name": "Host User"
                    })
                    .to_string(),
                ))
                .expect("req"),
        )
        .await
        .expect("resp");
    let host_body = body_json(host_resp).await;
    let host_id = Uuid::parse_str(host_body["user"]["id"].as_str().expect("id")).expect("uuid");
    let host_jwt = host_body["access_token"].as_str().expect("jwt");

    let other_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/auth/register")
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "email": other_email,
                        "password": "correct-horse-battery-staple",
                        "display_name": "Other User"
                    })
                    .to_string(),
                ))
                .expect("req"),
        )
        .await
        .expect("resp");
    let other_body = body_json(other_resp).await;
    let other_id = Uuid::parse_str(other_body["user"]["id"].as_str().expect("id")).expect("uuid");

    // 3rd request to /api/v1/auth/register exceeds rate limit of 2.
    let limited_resp = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/auth/register")
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "email": format!("third-{}@example.com", Uuid::new_v4()),
                        "password": "correct-horse-battery-staple",
                        "display_name": "Third User"
                    })
                    .to_string(),
                ))
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(limited_resp.status(), StatusCode::TOO_MANY_REQUESTS);
    assert!(limited_resp.headers().contains_key(RETRY_AFTER));

    // Non-vendor user is rejected by VendorAccount guard.
    let req = Request::builder()
        .uri("/api/v1/vendor/products")
        .header(AUTHORIZATION, format!("Bearer {host_jwt}"))
        .body(Body::empty())
        .expect("req");
    let (mut parts, _) = req.into_parts();
    let vendor_check = VendorAccount::from_request_parts(&mut parts, &state).await;
    assert!(matches!(vendor_check, Err(err) if err.status == StatusCode::FORBIDDEN));

    // Cross-user crate host guard rejects non-host user with 403.
    let vendor_id = Uuid::new_v4();
    let product_id = Uuid::new_v4();
    let pv_id = Uuid::new_v4();
    let crate_id = Uuid::new_v4();
    let suffix = Uuid::new_v4().simple().to_string();

    sqlx::query("INSERT INTO vendors (id, owner_user_id, slug, name) VALUES ($1, $2, $3, 'V')")
        .bind(vendor_id)
        .bind(host_id)
        .bind(format!("v-{suffix}"))
        .execute(&pool)
        .await
        .expect("vendor");
    sqlx::query("INSERT INTO products (id, vendor_id, slug, name, summary, description, category, state) VALUES ($1, $2, $3, 'P', 'S', 'D', 'cli', 'published')")
        .bind(product_id)
        .bind(vendor_id)
        .bind(format!("p-{suffix}"))
        .execute(&pool)
        .await
        .expect("product");
    sqlx::query("INSERT INTO price_versions (id, product_id, version, state, published_at) VALUES ($1, $2, 1, 'published', clock_timestamp())")
        .bind(pv_id)
        .bind(product_id)
        .execute(&pool)
        .await
        .expect("pv");
    let code = suffix
        .to_uppercase()
        .replace('0', "A")
        .replace('I', "B")
        .replace('L', "C")
        .replace('O', "D")
        .replace('U', "E")[..6]
        .to_string();
    sqlx::query("INSERT INTO crates (id, code, product_id, price_version_id, host_id, min_seats, max_seats, state, expires_at) VALUES ($1, $2, $3, $4, $5, 2, 10, 'OPEN', clock_timestamp() + INTERVAL '12 hours')")
        .bind(crate_id)
        .bind(&code)
        .bind(product_id)
        .bind(pv_id)
        .bind(host_id)
        .execute(&pool)
        .await
        .expect("crate");

    assert!(require_crate_host(&pool, crate_id, host_id).await.is_ok());
    let cross_res = require_crate_host(&pool, crate_id, other_id).await;
    assert!(matches!(cross_res, Err(err) if err.status == StatusCode::FORBIDDEN));
}
