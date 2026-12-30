use std::sync::Arc;

use api::build_router;
use api::checkout::reconcile::reconcile_unknown_payments;
use api::config::Config;
use api::inventory::reservation::expire_stale_reservations;
use api::state::AppState;
use axum::body::Body;
use axum::http::header::{AUTHORIZATION, CONTENT_TYPE};
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use mock_psp::{FaultConfig, MockPsp};
use psp::{sign_webhook_payload, ProviderPaymentStatus, WebhookPayload};
use serde_json::{json, Value};
use sqlx::postgres::PgPoolOptions;
use sqlx::PgPool;
use tower::ServiceExt;
use uuid::Uuid;

async fn setup() -> Option<(PgPool, Arc<MockPsp>, AppState)> {
    let Ok(url) = std::env::var("DATABASE_URL") else {
        eprintln!("DATABASE_URL not set; skipping checkout integration tests");
        return None;
    };
    let pool = PgPoolOptions::new()
        .max_connections(10)
        .connect(&url)
        .await
        .expect("connect to DATABASE_URL");

    sqlx::migrate!("../../migrations")
        .run(&pool)
        .await
        .expect("run migrations");

    let mut config = Config::from_env().expect("config");
    config.auth_rate_limit_per_minute = 500;
    config.jwt_secret = "checkout-test-jwt-secret".to_string();
    config.key_encryption_secret = "checkout-test-key-secret".to_string();
    config.psp_webhook_secret = "whsec_checkout_test".to_string();

    let mock_psp = Arc::new(MockPsp::with_webhook_secret(&config.psp_webhook_secret));
    let state = AppState::with_psp(pool.clone(), config, mock_psp.clone());
    Some((pool, mock_psp, state))
}

async fn body_json(resp: axum::response::Response) -> Value {
    let bytes = resp.into_body().collect().await.expect("body").to_bytes();
    serde_json::from_slice(&bytes).expect("json")
}

async fn register_user(app: &axum::Router, tag: &str) -> (Uuid, String) {
    let suffix = Uuid::new_v4().simple().to_string();
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/auth/register")
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "email": format!("buyer-{tag}-{suffix}@example.com"),
                        "password": "correct-horse-battery-staple",
                        "display_name": format!("Buyer {tag}")
                    })
                    .to_string(),
                ))
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(resp.status(), StatusCode::CREATED);
    let body = body_json(resp).await;
    let uid = Uuid::parse_str(body["user"]["id"].as_str().expect("id")).expect("uuid");
    let jwt = body["access_token"].as_str().expect("jwt").to_string();
    (uid, jwt)
}

async fn seed_published_product_with_keys(
    app: &axum::Router,
    pool: &PgPool,
    keys: Vec<&str>,
) -> Uuid {
    let (user_id, jwt) = register_user(app, "vendor").await;
    let suffix = Uuid::new_v4().simple().to_string();
    sqlx::query("INSERT INTO vendors (id, owner_user_id, slug, name) VALUES ($1, $2, $3, 'V')")
        .bind(Uuid::new_v4())
        .bind(user_id)
        .bind(format!("vnd-{suffix}"))
        .execute(pool)
        .await
        .expect("vendor");

    let create_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/vendor/products")
                .header(AUTHORIZATION, format!("Bearer {jwt}"))
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "slug": format!("solo-{suffix}"),
                        "name": "Solo Dev Tool",
                        "summary": "Fast tool",
                        "description": "Full tool",
                        "category": "cli"
                    })
                    .to_string(),
                ))
                .expect("req"),
        )
        .await
        .expect("resp");
    let pid =
        Uuid::parse_str(body_json(create_resp).await["id"].as_str().expect("id")).expect("uuid");

    app.clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!("/api/v1/vendor/products/{pid}/price-versions"))
                .header(AUTHORIZATION, format!("Bearer {jwt}"))
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "tiers": [{ "min_qty": 1, "unit_price": { "amount": 2500, "currency": "USD" } }]
                    })
                    .to_string(),
                ))
                .expect("req"),
        )
        .await
        .expect("pv");

    app.clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!("/api/v1/vendor/products/{pid}/publish"))
                .header(AUTHORIZATION, format!("Bearer {jwt}"))
                .body(Body::empty())
                .expect("req"),
        )
        .await
        .expect("publish");

    app.clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!("/api/v1/vendor/products/{pid}/keys"))
                .header(AUTHORIZATION, format!("Bearer {jwt}"))
                .header("idempotency-key", format!("upload-{suffix}"))
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(json!({ "keys": keys }).to_string()))
                .expect("req"),
        )
        .await
        .expect("keys");

    pid
}

#[tokio::test]
async fn concurrent_buyers_of_last_key_only_one_succeeds() {
    let Some((pool, _, state)) = setup().await else {
        return;
    };
    let app = build_router(state);
    let product_id = seed_published_product_with_keys(&app, &pool, vec!["SOLO-LAST-KEY-1"]).await;
    let (_, jwt_1) = register_user(&app, "c1").await;
    let (_, jwt_2) = register_user(&app, "c2").await;

    let req1 = Request::builder()
        .method("POST")
        .uri("/api/v1/checkout/solo")
        .header(AUTHORIZATION, format!("Bearer {jwt_1}"))
        .header("idempotency-key", format!("solo-1-{}", Uuid::new_v4()))
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(
            json!({ "product_id": product_id, "payment_method_token": "pm_tok_visa" }).to_string(),
        ))
        .expect("req1");

    let req2 = Request::builder()
        .method("POST")
        .uri("/api/v1/checkout/solo")
        .header(AUTHORIZATION, format!("Bearer {jwt_2}"))
        .header("idempotency-key", format!("solo-2-{}", Uuid::new_v4()))
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(
            json!({ "product_id": product_id, "payment_method_token": "pm_tok_visa" }).to_string(),
        ))
        .expect("req2");

    let (r1, r2) = tokio::join!(app.clone().oneshot(req1), app.clone().oneshot(req2));
    let r1 = r1.expect("r1");
    let r2 = r2.expect("r2");

    let mut statuses = [r1.status(), r2.status()];
    statuses.sort_by_key(|s| s.as_u16());
    assert_eq!(statuses, [StatusCode::CREATED, StatusCode::CONFLICT]);

    // Public license verification reveals only validity and product.
    let verify_resp = app
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(format!(
                    "/api/v1/licenses/verify?product_id={product_id}&key=SOLO-LAST-KEY-1"
                ))
                .body(Body::empty())
                .expect("verify req"),
        )
        .await
        .expect("verify resp");
    assert_eq!(verify_resp.status(), StatusCode::OK);
    let verify_body = body_json(verify_resp).await;
    assert_eq!(verify_body["valid"], true);
    assert_eq!(verify_body["product_id"], product_id.to_string());
    assert!(verify_body.get("user_id").is_none());
    assert!(verify_body.get("order_id").is_none());
}

#[tokio::test]
async fn replayed_solo_checkout_is_idempotent() {
    let Some((pool, _, state)) = setup().await else {
        return;
    };
    let app = build_router(state);
    let product_id =
        seed_published_product_with_keys(&app, &pool, vec!["REPLAY-KEY-1", "REPLAY-KEY-2"]).await;
    let (_, jwt) = register_user(&app, "replay").await;
    let idem_key = format!("idem-solo-{}", Uuid::new_v4());
    let payload =
        json!({ "product_id": product_id, "payment_method_token": "pm_tok_visa" }).to_string();

    let first = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/checkout/solo")
                .header(AUTHORIZATION, format!("Bearer {jwt}"))
                .header("idempotency-key", &idem_key)
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(payload.clone()))
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(first.status(), StatusCode::CREATED);
    let first_body = body_json(first).await;
    assert_eq!(first_body["payment_state"], "CAPTURED");

    let replay = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/checkout/solo")
                .header(AUTHORIZATION, format!("Bearer {jwt}"))
                .header("idempotency-key", &idem_key)
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(payload))
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(replay.status(), StatusCode::CREATED);
    let replay_body = body_json(replay).await;
    assert_eq!(replay_body["id"], first_body["id"]);

    // Second key must still be AVAILABLE.
    let available: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM license_keys WHERE product_id = $1 AND state = 'AVAILABLE'",
    )
    .bind(product_id)
    .fetch_one(&pool)
    .await
    .expect("count");
    assert_eq!(available, 1);

    // Same key with different body -> 422.
    let mismatch = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/checkout/solo")
                .header(AUTHORIZATION, format!("Bearer {jwt}"))
                .header("idempotency-key", &idem_key)
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({ "product_id": product_id, "payment_method_token": "pm_other" })
                        .to_string(),
                ))
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(mismatch.status(), StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn crash_between_provider_success_and_local_write_recovers() {
    let Some((pool, mock_psp, state)) = setup().await else {
        return;
    };
    let app = build_router(state.clone());
    let product_id = seed_published_product_with_keys(&app, &pool, vec!["RECOVER-KEY-1"]).await;
    let (_, jwt) = register_user(&app, "recover").await;

    // Provider succeeds on authorize, then times out before returning to API.
    mock_psp.set_faults(FaultConfig {
        timeout_after_success: true,
        ..Default::default()
    });

    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/checkout/solo")
                .header(AUTHORIZATION, format!("Bearer {jwt}"))
                .header("idempotency-key", format!("idem-rec-{}", Uuid::new_v4()))
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({ "product_id": product_id, "payment_method_token": "pm_tok_visa" })
                        .to_string(),
                ))
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(resp.status(), StatusCode::CREATED);
    let body = body_json(resp).await;
    let order_id = body["id"].as_str().expect("order id");
    assert_eq!(body["payment_state"], "UNKNOWN");

    // Reconciliation recovers the authorized payment, captures it, and issues the key.
    let count = reconcile_unknown_payments(&state).await.expect("reconcile");
    assert!(count >= 1);

    let order_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(format!("/api/v1/checkout/orders/{order_id}"))
                .header(AUTHORIZATION, format!("Bearer {jwt}"))
                .body(Body::empty())
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(order_resp.status(), StatusCode::OK);
    assert_eq!(body_json(order_resp).await["payment_state"], "CAPTURED");

    let licenses_resp = app
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/api/v1/licenses")
                .header(AUTHORIZATION, format!("Bearer {jwt}"))
                .body(Body::empty())
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(licenses_resp.status(), StatusCode::OK);
    let licenses_body = body_json(licenses_resp).await;
    let items = licenses_body["items"].as_array().expect("items");
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["key_value"], "RECOVER-KEY-1");
}

#[tokio::test]
async fn webhook_deduplication_out_of_order_and_reservation_expiry() {
    let Some((pool, _, state)) = setup().await else {
        return;
    };
    let app = build_router(state.clone());
    let product_id =
        seed_published_product_with_keys(&app, &pool, vec!["WHK-KEY-1", "EXP-KEY-1"]).await;
    let (_, jwt) = register_user(&app, "whk").await;

    let solo = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/checkout/solo")
                .header(AUTHORIZATION, format!("Bearer {jwt}"))
                .header("idempotency-key", format!("idem-whk-{}", Uuid::new_v4()))
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({ "product_id": product_id, "payment_method_token": "pm_tok_visa" })
                        .to_string(),
                ))
                .expect("req"),
        )
        .await
        .expect("resp");
    let order_id =
        Uuid::parse_str(body_json(solo).await["id"].as_str().expect("id")).expect("uuid");
    let psp_payment_id: String =
        sqlx::query_scalar("SELECT psp_payment_id FROM payments WHERE order_id = $1")
            .bind(order_id)
            .fetch_one(&pool)
            .await
            .expect("psp_payment_id");

    // Out-of-order payment.authorized webhook after CAPTURED must not regress state.
    let wh_payload = WebhookPayload {
        event_id: format!("whk_ooo_{}", Uuid::new_v4().simple()),
        event_type: "payment.authorized".into(),
        psp_payment_id,
        status: ProviderPaymentStatus::Authorized,
        amount: 2500,
        currency: "USD".into(),
        occurred_at: "1735529400".into(),
    };
    let wh_bytes = serde_json::to_vec(&wh_payload).expect("json");
    let sig = sign_webhook_payload(&state.config.psp_webhook_secret, 1_735_529_400, &wh_bytes)
        .expect("sign");

    let first_wh = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/checkout/webhooks/psp")
                .header("x-psp-signature", &sig)
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(wh_bytes.clone()))
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(first_wh.status(), StatusCode::OK);
    assert_eq!(body_json(first_wh).await["deduplicated"], false);

    let dup_wh = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/checkout/webhooks/psp")
                .header("x-psp-signature", &sig)
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(wh_bytes))
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(dup_wh.status(), StatusCode::OK);
    assert_eq!(body_json(dup_wh).await["deduplicated"], true);

    let state_after: String = sqlx::query_scalar("SELECT state FROM payments WHERE order_id = $1")
        .bind(order_id)
        .fetch_one(&pool)
        .await
        .expect("state");
    assert_eq!(state_after, "CAPTURED");

    // Reservation expiry test: mark remaining key RESERVED with old seat joined_at.
    let (exp_user, _) = register_user(&build_router(state.clone()), "exp").await;
    let pv_id: Uuid =
        sqlx::query_scalar("SELECT active_price_version_id FROM products WHERE id = $1")
            .bind(product_id)
            .fetch_one(&pool)
            .await
            .expect("pv");
    let exp_crate = Uuid::new_v4();
    let exp_seat = Uuid::new_v4();
    let code = Uuid::new_v4()
        .simple()
        .to_string()
        .to_uppercase()
        .replace('0', "A")
        .replace('I', "B")
        .replace('L', "C")
        .replace('O', "D")
        .replace('U', "E")[..6]
        .to_string();

    sqlx::query("INSERT INTO crates (id, code, product_id, price_version_id, host_id, min_seats, max_seats, state, expires_at) VALUES ($1, $2, $3, $4, $5, 1, 1, 'OPEN', clock_timestamp() + INTERVAL '1 hour')")
        .bind(exp_crate)
        .bind(&code)
        .bind(product_id)
        .bind(pv_id)
        .bind(exp_user)
        .execute(&pool)
        .await
        .expect("crate");
    sqlx::query("INSERT INTO crate_seats (id, crate_id, user_id, status, joined_at) VALUES ($1, $2, $3, 'ACTIVE', clock_timestamp() - INTERVAL '10 minutes')")
        .bind(exp_seat)
        .bind(exp_crate)
        .bind(exp_user)
        .execute(&pool)
        .await
        .expect("seat");
    sqlx::query("UPDATE license_keys SET state = 'RESERVED', reserved_seat_id = $2 WHERE product_id = $1 AND state = 'AVAILABLE'")
        .bind(product_id)
        .bind(exp_seat)
        .execute(&pool)
        .await
        .expect("reserve stale");

    let released = expire_stale_reservations(&pool, 60).await.expect("expire");
    assert!(released >= 1);
    let avail: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM license_keys WHERE product_id = $1 AND state = 'AVAILABLE'",
    )
    .bind(product_id)
    .fetch_one(&pool)
    .await
    .expect("avail");
    assert_eq!(avail, 1);
}
