use std::sync::Arc;

use api::auth::tokens::issue_access_token;
use api::build_router;
use api::config::Config;
use api::state::AppState;
use axum::body::Body;
use axum::http::header::{AUTHORIZATION, CONTENT_TYPE};
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use sqlx::postgres::PgPoolOptions;
use sqlx::PgPool;
use tower::ServiceExt;
use uuid::Uuid;

async fn setup() -> Option<(PgPool, AppState)> {
    let Ok(url) = std::env::var("DATABASE_URL") else {
        eprintln!("DATABASE_URL not set; skipping crate integration tests");
        return None;
    };
    let pool = PgPoolOptions::new()
        .max_connections(25)
        .connect(&url)
        .await
        .expect("connect to DATABASE_URL");

    sqlx::migrate!("../../migrations")
        .run(&pool)
        .await
        .expect("run migrations");

    let mut config = Config::from_env().expect("config");
    config.auth_rate_limit_per_minute = 500;
    config.jwt_secret = "crate-test-jwt-secret".to_string();
    config.key_encryption_secret = "crate-test-key-secret".to_string();

    let state = AppState::new(pool.clone(), config);
    Some((pool, state))
}

async fn body_json(resp: axum::response::Response) -> Value {
    let bytes = resp.into_body().collect().await.expect("body").to_bytes();
    serde_json::from_slice(&bytes).expect("json")
}

async fn register_user(app: &axum::Router, tag: &str) -> (Uuid, String) {
    let suffix = Uuid::new_v4().simple().to_string();
    let email = format!("crate-user-{tag}-{suffix}@example.com");
    let reg = app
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
                        "display_name": format!("User {tag}")
                    })
                    .to_string(),
                ))
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(reg.status(), StatusCode::CREATED);
    let body = body_json(reg).await;
    let user_id = Uuid::parse_str(body["user"]["id"].as_str().expect("id")).expect("uuid");
    let jwt = body["access_token"].as_str().expect("jwt").to_string();
    (user_id, jwt)
}

async fn seed_product_with_tiers(
    pool: &PgPool,
    owner_user_id: Uuid,
    tiers: &[(i32, i64)],
    key_count: usize,
) -> Uuid {
    let suffix = Uuid::new_v4().simple().to_string();
    let vendor_id = Uuid::new_v4();
    sqlx::query("INSERT INTO vendors (id, owner_user_id, slug, name) VALUES ($1, $2, $3, $4)")
        .bind(vendor_id)
        .bind(owner_user_id)
        .bind(format!("vnd-{suffix}"))
        .bind(format!("Vendor {suffix}"))
        .execute(pool)
        .await
        .expect("insert vendor");

    let product_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO products (id, vendor_id, slug, name, summary, description, category, state, version)
         VALUES ($1, $2, $3, $4, 'Crate test product', 'Full description.', 'cli-tools', 'draft', 1)",
    )
    .bind(product_id)
    .bind(vendor_id)
    .bind(format!("prd-{suffix}"))
    .bind(format!("Crate Tool {suffix}"))
    .execute(pool)
    .await
    .expect("insert product");

    let pv_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO price_versions (id, product_id, version, state, published_at)
         VALUES ($1, $2, 1, 'draft', NULL)",
    )
    .bind(pv_id)
    .bind(product_id)
    .execute(pool)
    .await
    .expect("insert pv");

    for &(min_qty, amount) in tiers {
        sqlx::query(
            "INSERT INTO price_tiers (id, price_version_id, min_qty, unit_price_amount, currency)
             VALUES ($1, $2, $3, $4, 'USD')",
        )
        .bind(Uuid::new_v4())
        .bind(pv_id)
        .bind(min_qty)
        .bind(amount)
        .execute(pool)
        .await
        .expect("insert tier");
    }

    sqlx::query(
        "UPDATE price_versions SET state = 'published', published_at = clock_timestamp() WHERE id = $1",
    )
    .bind(pv_id)
    .execute(pool)
    .await
    .expect("publish pv");

    sqlx::query(
        "UPDATE products SET state = 'published', active_price_version_id = $1 WHERE id = $2",
    )
    .bind(pv_id)
    .bind(product_id)
    .execute(pool)
    .await
    .expect("publish product");

    for i in 0..key_count {
        sqlx::query(
            "INSERT INTO license_keys (id, product_id, key_value, state)
             VALUES ($1, $2, $3, 'AVAILABLE')",
        )
        .bind(Uuid::new_v4())
        .bind(product_id)
        .bind(format!("enc:v1:key-{suffix}-{i}"))
        .execute(pool)
        .await
        .expect("insert key");
    }

    product_id
}

#[tokio::test]
async fn create_preview_list_and_detail_crate() {
    let Some((pool, state)) = setup().await else {
        return;
    };
    let app = build_router(state);
    let (host_id, host_jwt) = register_user(&app, "host").await;
    let (_, outsider_jwt) = register_user(&app, "outsider").await;

    let product_id = seed_product_with_tiers(&pool, host_id, &[(2, 4900), (5, 3900)], 5).await;

    // First tier min_qty (2) > min_seats (1) -> 422.
    let bad_min_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/crates")
                .header(AUTHORIZATION, format!("Bearer {host_jwt}"))
                .header("idempotency-key", format!("crate-bad-{}", Uuid::new_v4()))
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "product_id": product_id,
                        "min_seats": 1,
                        "max_seats": 5,
                        "duration_hours": 24
                    })
                    .to_string(),
                ))
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(bad_min_resp.status(), StatusCode::UNPROCESSABLE_ENTITY);

    // Valid crate creation -> 201 with 6-char Crockford code.
    let idem_key = format!("crate-create-{}", Uuid::new_v4());
    let create_payload = json!({
        "product_id": product_id,
        "min_seats": 5,
        "max_seats": 10,
        "duration_hours": 24
    })
    .to_string();

    let create_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/crates")
                .header(AUTHORIZATION, format!("Bearer {host_jwt}"))
                .header("idempotency-key", &idem_key)
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(create_payload.clone()))
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(create_resp.status(), StatusCode::CREATED);
    let created = body_json(create_resp).await;
    let crate_id = created["id"].as_str().expect("crate id");
    let code = created["code"].as_str().expect("code");
    assert_eq!(code.len(), 6);
    assert_eq!(created["state"], "OPEN");
    assert_eq!(created["promised_max_unit_price"]["amount"], 3900);
    assert_eq!(created["current_unit_price"]["amount"], 3900);

    // Idempotency replay returns same crate.
    let replay_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/crates")
                .header(AUTHORIZATION, format!("Bearer {host_jwt}"))
                .header("idempotency-key", &idem_key)
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(create_payload))
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(replay_resp.status(), StatusCode::CREATED);
    assert_eq!(body_json(replay_resp).await["id"], crate_id);

    // Public preview by code (no auth).
    let preview_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(format!("/api/v1/crates/code/{code}"))
                .body(Body::empty())
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(preview_resp.status(), StatusCode::OK);
    let preview = body_json(preview_resp).await;
    assert_eq!(preview["id"], crate_id);
    assert_eq!(preview["tiers"].as_array().expect("tiers").len(), 2);

    // Host can list and view detail; outsider gets 403 on detail.
    let list_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/api/v1/crates?state=OPEN")
                .header(AUTHORIZATION, format!("Bearer {host_jwt}"))
                .body(Body::empty())
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(list_resp.status(), StatusCode::OK);
    let list_body = body_json(list_resp).await;
    assert!(list_body["items"]
        .as_array()
        .expect("items")
        .iter()
        .any(|c| c["id"] == crate_id));

    let outsider_resp = app
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(format!("/api/v1/crates/{crate_id}"))
                .header(AUTHORIZATION, format!("Bearer {outsider_jwt}"))
                .body(Body::empty())
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(outsider_resp.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn claim_seat_reserves_one_key_and_enforces_capacity() {
    let Some((pool, state)) = setup().await else {
        return;
    };
    let app = build_router(state);
    let (host_id, host_jwt) = register_user(&app, "claim-host").await;
    let (_, buyer1_jwt) = register_user(&app, "claim-b1").await;
    let (_, buyer2_jwt) = register_user(&app, "claim-b2").await;

    let product_id = seed_product_with_tiers(&pool, host_id, &[(1, 4900), (2, 3900)], 2).await;

    let create_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/crates")
                .header(AUTHORIZATION, format!("Bearer {host_jwt}"))
                .header("idempotency-key", format!("crate-{}", Uuid::new_v4()))
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "product_id": product_id,
                        "min_seats": 1,
                        "max_seats": 2,
                        "duration_hours": 24
                    })
                    .to_string(),
                ))
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(create_resp.status(), StatusCode::CREATED);
    let crate_id = body_json(create_resp).await["id"]
        .as_str()
        .expect("id")
        .to_string();

    // Buyer 1 claims first seat -> 201 and 1 key reserved.
    let join1_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!("/api/v1/crates/{crate_id}/join"))
                .header(AUTHORIZATION, format!("Bearer {buyer1_jwt}"))
                .header("idempotency-key", format!("join1-{}", Uuid::new_v4()))
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({ "payment_method_token": "pm_tok_visa_4242" }).to_string(),
                ))
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(join1_resp.status(), StatusCode::CREATED);
    let join1 = body_json(join1_resp).await;
    assert_eq!(join1["seat"]["payment_state"], "AUTHORIZED");
    assert_eq!(join1["crate"]["authorized_seats"], 1);
    assert_eq!(join1["crate"]["state"], "OPEN");
    let seat1_id = Uuid::parse_str(join1["seat"]["id"].as_str().expect("seat id")).expect("uuid");

    let reserved_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint FROM license_keys WHERE reserved_seat_id = $1 AND state = 'RESERVED'",
    )
    .bind(seat1_id)
    .fetch_one(&pool)
    .await
    .expect("count");
    assert_eq!(reserved_count, 1);

    // Duplicate join by buyer 1 -> 409 ALREADY_JOINED.
    let dup_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!("/api/v1/crates/{crate_id}/join"))
                .header(AUTHORIZATION, format!("Bearer {buyer1_jwt}"))
                .header("idempotency-key", format!("join1-dup-{}", Uuid::new_v4()))
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({ "payment_method_token": "pm_tok_visa_4242" }).to_string(),
                ))
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(dup_resp.status(), StatusCode::CONFLICT);
    assert_eq!(body_json(dup_resp).await["code"], "ALREADY_JOINED");

    // Buyer 2 claims second (last) seat -> 201.
    let join2_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!("/api/v1/crates/{crate_id}/join"))
                .header(AUTHORIZATION, format!("Bearer {buyer2_jwt}"))
                .header("idempotency-key", format!("join2-{}", Uuid::new_v4()))
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({ "payment_method_token": "pm_tok_visa_4242" }).to_string(),
                ))
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(join2_resp.status(), StatusCode::CREATED);
    let join2 = body_json(join2_resp).await;
    assert_eq!(join2["seat"]["payment_state"], "AUTHORIZED");
    assert_eq!(join2["crate"]["authorized_seats"], 2);
    assert_eq!(join2["crate"]["state"], "LOCKED");

    // Host tries to claim a 3rd seat -> 409 CRATE_NOT_OPEN (crate locked at max_seats).
    let full_resp = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!("/api/v1/crates/{crate_id}/join"))
                .header(AUTHORIZATION, format!("Bearer {host_jwt}"))
                .header("idempotency-key", format!("join3-{}", Uuid::new_v4()))
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({ "payment_method_token": "pm_tok_visa_4242" }).to_string(),
                ))
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(full_resp.status(), StatusCode::CONFLICT);
    assert_eq!(body_json(full_resp).await["code"], "CRATE_NOT_OPEN");
}

#[tokio::test]
async fn declined_payment_releases_reserved_key_and_drops_seat() {
    let Some((pool, state)) = setup().await else {
        return;
    };
    let app = build_router(state);
    let (host_id, host_jwt) = register_user(&app, "dec-host").await;
    let (_, buyer_jwt) = register_user(&app, "dec-buyer").await;

    let product_id = seed_product_with_tiers(&pool, host_id, &[(1, 3500)], 1).await;

    let create_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/crates")
                .header(AUTHORIZATION, format!("Bearer {host_jwt}"))
                .header("idempotency-key", format!("crate-dec-{}", Uuid::new_v4()))
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "product_id": product_id,
                        "min_seats": 1,
                        "max_seats": 2,
                        "duration_hours": 24
                    })
                    .to_string(),
                ))
                .expect("req"),
        )
        .await
        .expect("resp");
    let crate_id = body_json(create_resp).await["id"]
        .as_str()
        .expect("id")
        .to_string();

    let decline_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!("/api/v1/crates/{crate_id}/join"))
                .header(AUTHORIZATION, format!("Bearer {buyer_jwt}"))
                .header("idempotency-key", format!("dec-join-{}", Uuid::new_v4()))
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({ "payment_method_token": "pm_decline_card" }).to_string(),
                ))
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(decline_resp.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body_json(decline_resp).await["code"], "PAYMENT_DECLINED");

    let available_keys: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint FROM license_keys WHERE product_id = $1 AND state = 'AVAILABLE'",
    )
    .bind(product_id)
    .fetch_one(&pool)
    .await
    .expect("count");
    assert_eq!(available_keys, 1);

    // Same buyer can now retry with a valid card and succeed.
    let retry_resp = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!("/api/v1/crates/{crate_id}/join"))
                .header(AUTHORIZATION, format!("Bearer {buyer_jwt}"))
                .header("idempotency-key", format!("ok-join-{}", Uuid::new_v4()))
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({ "payment_method_token": "pm_tok_visa_4242" }).to_string(),
                ))
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(retry_resp.status(), StatusCode::CREATED);
}

#[tokio::test]
async fn leave_seat_and_cancel_crate_void_holds_and_release_keys() {
    let Some((pool, state)) = setup().await else {
        return;
    };
    let app = build_router(state);
    let (host_id, host_jwt) = register_user(&app, "lc-host").await;
    let (_, b1_jwt) = register_user(&app, "lc-b1").await;
    let (_, b2_jwt) = register_user(&app, "lc-b2").await;

    let product_id = seed_product_with_tiers(&pool, host_id, &[(1, 4000)], 2).await;

    let create_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/crates")
                .header(AUTHORIZATION, format!("Bearer {host_jwt}"))
                .header("idempotency-key", format!("lc-create-{}", Uuid::new_v4()))
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "product_id": product_id,
                        "min_seats": 1,
                        "max_seats": 3,
                        "duration_hours": 24
                    })
                    .to_string(),
                ))
                .expect("req"),
        )
        .await
        .expect("resp");
    let crate_id = body_json(create_resp).await["id"]
        .as_str()
        .expect("id")
        .to_string();

    // Buyer 1 and Buyer 2 join.
    for (i, jwt) in [&b1_jwt, &b2_jwt].iter().enumerate() {
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri(format!("/api/v1/crates/{crate_id}/join"))
                    .header(AUTHORIZATION, format!("Bearer {jwt}"))
                    .header("idempotency-key", format!("lc-j{i}-{}", Uuid::new_v4()))
                    .header(CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        json!({ "payment_method_token": "pm_tok_visa_4242" }).to_string(),
                    ))
                    .expect("req"),
            )
            .await
            .expect("resp");
        assert_eq!(resp.status(), StatusCode::CREATED);
    }

    // Buyer 1 leaves -> 200, authorized_seats drops to 1, 1 key released back to AVAILABLE.
    let leave_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("DELETE")
                .uri(format!("/api/v1/crates/{crate_id}/seats/me"))
                .header(AUTHORIZATION, format!("Bearer {b1_jwt}"))
                .header("idempotency-key", format!("lc-leave-{}", Uuid::new_v4()))
                .body(Body::empty())
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(leave_resp.status(), StatusCode::OK);
    let leave_body = body_json(leave_resp).await;
    assert_eq!(leave_body["authorized_seats"], 1);

    let avail_after_leave: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint FROM license_keys WHERE product_id = $1 AND state = 'AVAILABLE'",
    )
    .bind(product_id)
    .fetch_one(&pool)
    .await
    .expect("count");
    assert_eq!(avail_after_leave, 1);

    // Non-host cannot cancel -> 403.
    let non_host_cancel = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!("/api/v1/crates/{crate_id}/cancel"))
                .header(AUTHORIZATION, format!("Bearer {b2_jwt}"))
                .header("idempotency-key", format!("lc-badc-{}", Uuid::new_v4()))
                .body(Body::empty())
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(non_host_cancel.status(), StatusCode::FORBIDDEN);

    // Host cancels -> 200, state = CANCELLED, Buyer 2's payment VOIDED, all 2 keys AVAILABLE.
    let cancel_resp = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!("/api/v1/crates/{crate_id}/cancel"))
                .header(AUTHORIZATION, format!("Bearer {host_jwt}"))
                .header("idempotency-key", format!("lc-cancel-{}", Uuid::new_v4()))
                .body(Body::empty())
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(cancel_resp.status(), StatusCode::OK);
    let cancel_body = body_json(cancel_resp).await;
    assert_eq!(cancel_body["state"], "CANCELLED");
    assert_eq!(cancel_body["authorized_seats"], 0);

    let avail_after_cancel: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint FROM license_keys WHERE product_id = $1 AND state = 'AVAILABLE'",
    )
    .bind(product_id)
    .fetch_one(&pool)
    .await
    .expect("count");
    assert_eq!(avail_after_cancel, 2);

    let voided_payments: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint
         FROM payments p
         JOIN orders o ON o.id = p.order_id
         WHERE o.crate_id = $1 AND p.state = 'VOIDED'",
    )
    .bind(Uuid::parse_str(&crate_id).expect("uuid"))
    .fetch_one(&pool)
    .await
    .expect("count");
    assert_eq!(voided_payments, 2);
}

#[tokio::test]
async fn abandoned_seat_holds_expire_and_free_seat_and_key() {
    let Some((pool, state)) = setup().await else {
        return;
    };
    let app = build_router(state);
    let (host_id, host_jwt) = register_user(&app, "exp-host").await;
    let (buyer1_id, _) = register_user(&app, "exp-b1").await;
    let (_, buyer2_jwt) = register_user(&app, "exp-b2").await;

    let product_id = seed_product_with_tiers(&pool, host_id, &[(1, 3000)], 1).await;

    let create_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/crates")
                .header(AUTHORIZATION, format!("Bearer {host_jwt}"))
                .header("idempotency-key", format!("exp-create-{}", Uuid::new_v4()))
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "product_id": product_id,
                        "min_seats": 1,
                        "max_seats": 1,
                        "duration_hours": 24
                    })
                    .to_string(),
                ))
                .expect("req"),
        )
        .await
        .expect("resp");
    let crate_id =
        Uuid::parse_str(body_json(create_resp).await["id"].as_str().expect("id")).expect("uuid");

    // Simulate an abandoned AUTHORIZING hold from 120 seconds ago.
    let seat_id = Uuid::new_v4();
    let order_id = Uuid::new_v4();
    let payment_id = Uuid::new_v4();
    let key_id: Uuid = sqlx::query_scalar(
        "SELECT id FROM license_keys WHERE product_id = $1 AND state = 'AVAILABLE' LIMIT 1",
    )
    .bind(product_id)
    .fetch_one(&pool)
    .await
    .expect("key");

    sqlx::query(
        "INSERT INTO crate_seats (id, demo_id, crate_id, user_id, status, joined_at)
         VALUES ($1, NULL, $2, $3, 'ACTIVE', clock_timestamp() - INTERVAL '120 seconds')",
    )
    .bind(seat_id)
    .bind(crate_id)
    .bind(buyer1_id)
    .execute(&pool)
    .await
    .expect("insert seat");

    sqlx::query("UPDATE license_keys SET state = 'RESERVED', reserved_seat_id = $2 WHERE id = $1")
        .bind(key_id)
        .bind(seat_id)
        .execute(&pool)
        .await
        .expect("reserve key");

    sqlx::query("UPDATE crate_seats SET license_key_id = $2 WHERE id = $1")
        .bind(seat_id)
        .bind(key_id)
        .execute(&pool)
        .await
        .expect("link key");

    sqlx::query(
        "INSERT INTO orders (id, demo_id, crate_id, seat_id, user_id, authorized_amount, currency)
         VALUES ($1, NULL, $2, $3, $4, 3000, 'USD')",
    )
    .bind(order_id)
    .bind(crate_id)
    .bind(seat_id)
    .bind(buyer1_id)
    .execute(&pool)
    .await
    .expect("insert order");

    sqlx::query(
        "INSERT INTO payments (
            id, demo_id, order_id, state, authorized_amount, currency, outbound_idempotency_key
         )
         VALUES ($1, NULL, $2, 'AUTHORIZING', 3000, 'USD', $3)",
    )
    .bind(payment_id)
    .bind(order_id)
    .bind(format!("authorize:{payment_id}"))
    .execute(&pool)
    .await
    .expect("insert payment");

    let released = api::crates::expire_abandoned_holds(&pool, 60)
        .await
        .expect("expire");
    assert!(released >= 1);

    let seat_status: String = sqlx::query_scalar("SELECT status FROM crate_seats WHERE id = $1")
        .bind(seat_id)
        .fetch_one(&pool)
        .await
        .expect("seat status");
    assert_eq!(seat_status, "DROPPED");

    let payment_state: String = sqlx::query_scalar("SELECT state FROM payments WHERE id = $1")
        .bind(payment_id)
        .fetch_one(&pool)
        .await
        .expect("payment state");
    assert_eq!(payment_state, "FAILED");

    // Buyer 2 can now claim that freed last seat and key.
    let join_resp = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!("/api/v1/crates/{crate_id}/join"))
                .header(AUTHORIZATION, format!("Bearer {buyer2_jwt}"))
                .header("idempotency-key", format!("exp-j2-{}", Uuid::new_v4()))
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({ "payment_method_token": "pm_tok_visa_4242" }).to_string(),
                ))
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(join_resp.status(), StatusCode::CREATED);
}

#[tokio::test]
async fn hundred_concurrent_claims_for_last_seat_exactly_one_wins() {
    let Some((pool, state)) = setup().await else {
        return;
    };
    let jwt_secret = state.config.jwt_secret.clone();
    let app = build_router(state);
    let (host_id, host_jwt) = register_user(&app, "contend-host").await;
    let (_, first_buyer_jwt) = register_user(&app, "contend-first").await;

    let product_id = seed_product_with_tiers(&pool, host_id, &[(1, 4500), (2, 3500)], 10).await;

    let create_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/crates")
                .header(AUTHORIZATION, format!("Bearer {host_jwt}"))
                .header("idempotency-key", format!("cnt-create-{}", Uuid::new_v4()))
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "product_id": product_id,
                        "min_seats": 1,
                        "max_seats": 2,
                        "duration_hours": 24
                    })
                    .to_string(),
                ))
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(create_resp.status(), StatusCode::CREATED);
    let crate_id_str = body_json(create_resp).await["id"]
        .as_str()
        .expect("id")
        .to_string();
    let crate_id = Uuid::parse_str(&crate_id_str).expect("uuid");

    // Claim the first seat so only 1 seat (the last seat) remains.
    let first_join = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!("/api/v1/crates/{crate_id_str}/join"))
                .header(AUTHORIZATION, format!("Bearer {first_buyer_jwt}"))
                .header("idempotency-key", format!("cnt-first-{}", Uuid::new_v4()))
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({ "payment_method_token": "pm_tok_visa_4242" }).to_string(),
                ))
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(first_join.status(), StatusCode::CREATED);

    // Seed 100 contending users and mint their JWTs.
    let contender_count = 100usize;
    let tag = Uuid::new_v4().simple().to_string();
    let mut user_ids = Vec::with_capacity(contender_count);
    let mut emails = Vec::with_capacity(contender_count);
    let mut display_names = Vec::with_capacity(contender_count);
    for i in 0..contender_count {
        user_ids.push(Uuid::new_v4());
        emails.push(format!("contend-{tag}-{i}@example.com"));
        display_names.push(format!("Contender {i}"));
    }

    sqlx::query(
        "INSERT INTO users (id, email, password_hash, display_name)
         SELECT id, email, 'test-hash', display_name
         FROM UNNEST($1::uuid[], $2::text[], $3::text[]) AS t(id, email, display_name)",
    )
    .bind(&user_ids)
    .bind(&emails)
    .bind(&display_names)
    .execute(&pool)
    .await
    .expect("insert 100 contenders");

    let barrier = Arc::new(tokio::sync::Barrier::new(contender_count));
    let mut join_set = tokio::task::JoinSet::new();

    for i in 0..contender_count {
        let jwt = issue_access_token(user_ids[i], &emails[i], &jwt_secret, 900).expect("jwt");
        let app_clone = app.clone();
        let crate_id_clone = crate_id_str.clone();
        let barrier_clone = Arc::clone(&barrier);

        join_set.spawn(async move {
            barrier_clone.wait().await;
            let resp = app_clone
                .oneshot(
                    Request::builder()
                        .method("POST")
                        .uri(format!("/api/v1/crates/{crate_id_clone}/join"))
                        .header(AUTHORIZATION, format!("Bearer {jwt}"))
                        .header("idempotency-key", format!("cnt-{i}-{}", Uuid::new_v4()))
                        .header(CONTENT_TYPE, "application/json")
                        .body(Body::from(
                            json!({ "payment_method_token": "pm_tok_visa_4242" }).to_string(),
                        ))
                        .expect("req"),
                )
                .await
                .expect("resp");
            resp.status()
        });
    }

    let mut created = 0usize;
    let mut conflicts = 0usize;
    let mut other_statuses = Vec::new();
    while let Some(res) = join_set.join_next().await {
        let status = res.expect("task");
        if status == StatusCode::CREATED {
            created += 1;
        } else if status == StatusCode::CONFLICT {
            conflicts += 1;
        } else {
            other_statuses.push(status);
        }
    }

    assert!(
        other_statuses.is_empty(),
        "unexpected statuses: {other_statuses:?}"
    );
    assert_eq!(created, 1, "exactly one contender must win the last seat");
    assert_eq!(conflicts, 99, "99 contenders must receive 409 Conflict");

    let active_seats: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint FROM crate_seats WHERE crate_id = $1 AND status = 'ACTIVE'",
    )
    .bind(crate_id)
    .fetch_one(&pool)
    .await
    .expect("active seats");
    assert_eq!(active_seats, 2);

    let reserved_keys: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint FROM license_keys WHERE product_id = $1 AND state = 'RESERVED'",
    )
    .bind(product_id)
    .fetch_one(&pool)
    .await
    .expect("reserved keys");
    assert_eq!(reserved_keys, 2);

    let crate_state: String = sqlx::query_scalar("SELECT state FROM crates WHERE id = $1")
        .bind(crate_id)
        .fetch_one(&pool)
        .await
        .expect("crate state");
    assert_eq!(crate_state, "LOCKED");
}
