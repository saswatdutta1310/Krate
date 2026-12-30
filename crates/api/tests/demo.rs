use api::auth::tokens::issue_access_token;
use api::build_router;
use api::config::Config;
use api::demo::cleanup_expired_demo_sessions;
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
        eprintln!("DATABASE_URL not set; skipping demo integration tests");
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
    config.auth_rate_limit_per_minute = 200;
    config.jwt_secret = "demo-test-jwt-secret".to_string();
    config.key_encryption_secret = "demo-test-key-secret".to_string();

    let state = AppState::new(pool.clone(), config);
    Some((pool, state))
}

async fn body_json(resp: axum::response::Response) -> Value {
    let bytes = resp.into_body().collect().await.expect("body").to_bytes();
    serde_json::from_slice(&bytes).expect("json")
}

#[tokio::test]
async fn demo_session_personas_scenarios_and_isolation() {
    let Some((pool, state)) = setup().await else {
        return;
    };
    let secret = state.config.jwt_secret.clone();
    let app = build_router(state);

    // Create a real (non-demo) user, vendor, product, and crate to test isolation against.
    let suffix = Uuid::new_v4().simple().to_string();
    let real_user_id = Uuid::new_v4();
    let real_email = format!("real-{suffix}@example.com");
    sqlx::query(
        "INSERT INTO users (id, demo_id, email, password_hash, display_name)
         VALUES ($1, NULL, $2, 'hash', 'Real User')",
    )
    .bind(real_user_id)
    .bind(&real_email)
    .execute(&pool)
    .await
    .expect("real user");
    let real_jwt = issue_access_token(real_user_id, &real_email, &secret, 900).expect("real jwt");

    let real_vendor_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO vendors (id, demo_id, owner_user_id, slug, name)
         VALUES ($1, NULL, $2, $3, 'Real Vendor')",
    )
    .bind(real_vendor_id)
    .bind(real_user_id)
    .bind(format!("real-vnd-{suffix}"))
    .execute(&pool)
    .await
    .expect("real vendor");

    let real_product_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO products (id, demo_id, vendor_id, slug, name, summary, description, category, state, version)
         VALUES ($1, NULL, $2, $3, 'Real Product', 'Sum', 'Desc', 'cli-tools', 'draft', 1)",
    )
    .bind(real_product_id)
    .bind(real_vendor_id)
    .bind(format!("real-prd-{suffix}"))
    .execute(&pool)
    .await
    .expect("real product");

    let real_pv_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO price_versions (id, product_id, version, state, published_at)
         VALUES ($1, $2, 1, 'draft', NULL)",
    )
    .bind(real_pv_id)
    .bind(real_product_id)
    .execute(&pool)
    .await
    .expect("real pv");
    sqlx::query(
        "INSERT INTO price_tiers (id, price_version_id, min_qty, unit_price_amount, currency)
         VALUES ($1, $2, 1, 5000, 'USD')",
    )
    .bind(Uuid::new_v4())
    .bind(real_pv_id)
    .execute(&pool)
    .await
    .expect("real tier");
    sqlx::query(
        "UPDATE price_versions SET state = 'published', published_at = clock_timestamp() WHERE id = $1",
    )
    .bind(real_pv_id)
    .execute(&pool)
    .await
    .expect("pub pv");
    sqlx::query(
        "UPDATE products SET state = 'published', active_price_version_id = $1 WHERE id = $2",
    )
    .bind(real_pv_id)
    .bind(real_product_id)
    .execute(&pool)
    .await
    .expect("pub prd");

    let real_crate_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO crates (
            id, demo_id, code, product_id, price_version_id, host_id,
            min_seats, max_seats, state, version, expires_at
         )
         VALUES ($1, NULL, $2, $3, $4, $5, 1, 5, 'OPEN', 1, clock_timestamp() + INTERVAL '2 hours')",
    )
    .bind(real_crate_id)
    .bind(format!("R{}", suffix[..5].to_ascii_uppercase()))
    .bind(real_product_id)
    .bind(real_pv_id)
    .bind(real_user_id)
    .execute(&pool)
    .await
    .expect("real crate");

    // 1. Create two isolated demo sessions.
    let d1_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/demo/sessions")
                .body(Body::empty())
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(d1_resp.status(), StatusCode::CREATED);
    let d1 = body_json(d1_resp).await;
    let demo1_id = d1["demo_id"].as_str().expect("demo1 id");
    let demo1_crate_id = d1["crate_id"].as_str().expect("demo1 crate id");
    let demo1_host_jwt = d1["personas"][0]["access_token"].as_str().expect("jwt");
    assert_eq!(d1["personas"].as_array().expect("personas").len(), 3);

    let d2_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/demo/sessions")
                .body(Body::empty())
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(d2_resp.status(), StatusCode::CREATED);
    let d2 = body_json(d2_resp).await;
    let demo2_id = d2["demo_id"].as_str().expect("demo2 id");
    let demo2_crate_id = d2["crate_id"].as_str().expect("demo2 crate id");

    // 2. Demo 1 token CANNOT read or mutate real (demo_id IS NULL) resources or Demo 2 resources.
    for uri in [
        format!("/api/v1/catalog/products/{real_product_id}"),
        format!("/api/v1/crates/{real_crate_id}"),
        format!("/api/v1/crates/{real_crate_id}/audit"),
        format!("/api/v1/crates/{demo2_crate_id}"),
    ] {
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("GET")
                    .uri(&uri)
                    .header(AUTHORIZATION, format!("Bearer {demo1_host_jwt}"))
                    .body(Body::empty())
                    .expect("req"),
            )
            .await
            .expect("resp");
        assert_eq!(resp.status(), StatusCode::NOT_FOUND, "GET {uri} must 404");
    }

    // Demo 1 token cannot join real crate or cancel real crate.
    let join_real = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!("/api/v1/crates/{real_crate_id}/join"))
                .header(AUTHORIZATION, format!("Bearer {demo1_host_jwt}"))
                .header("idempotency-key", format!("iso-j-{}", Uuid::new_v4()))
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({ "payment_method_token": "pm_tok_visa_4242" }).to_string(),
                ))
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(join_real.status(), StatusCode::NOT_FOUND);

    // Demo 1 token cannot switch persona or run scenario on Demo 2; real token cannot run on Demo 1.
    let cross_switch = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!("/api/v1/demo/sessions/{demo2_id}/personas/switch"))
                .header(AUTHORIZATION, format!("Bearer {demo1_host_jwt}"))
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(json!({ "persona": "buyer_1" }).to_string()))
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(cross_switch.status(), StatusCode::FORBIDDEN);

    let real_on_demo = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!(
                    "/api/v1/demo/sessions/{demo1_id}/scenarios/card_decline"
                ))
                .header(AUTHORIZATION, format!("Bearer {real_jwt}"))
                .body(Body::empty())
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(real_on_demo.status(), StatusCode::FORBIDDEN);

    // Real user cannot see demo1 crate.
    let real_get_demo_crate = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(format!("/api/v1/crates/{demo1_crate_id}"))
                .header(AUTHORIZATION, format!("Bearer {real_jwt}"))
                .body(Body::empty())
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(real_get_demo_crate.status(), StatusCode::NOT_FOUND);

    // 3. Switch persona within Demo 1 and run all 5 demo scenarios.
    let switch_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!("/api/v1/demo/sessions/{demo1_id}/personas/switch"))
                .header(AUTHORIZATION, format!("Bearer {demo1_host_jwt}"))
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(json!({ "persona": "buyer_1" }).to_string()))
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(switch_resp.status(), StatusCode::OK);
    let buyer1_jwt = body_json(switch_resp).await["access_token"]
        .as_str()
        .expect("b1 jwt")
        .to_string();

    for scenario in [
        "card_decline",
        "last_seat_race",
        "duplicate_webhook",
        "capture_timeout",
        "force_deadline",
    ] {
        let sc_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri(format!(
                        "/api/v1/demo/sessions/{demo1_id}/scenarios/{scenario}"
                    ))
                    .header(AUTHORIZATION, format!("Bearer {buyer1_jwt}"))
                    .body(Body::empty())
                    .expect("req"),
            )
            .await
            .expect("resp");
        assert_eq!(sc_resp.status(), StatusCode::OK, "scenario {scenario}");
    }

    // 4. Expire Demo 1 and run cleanup -> removes demo1 rows and rejects demo1 token.
    let d1_uuid = Uuid::parse_str(demo1_id).expect("uuid");
    sqlx::query(
        "UPDATE demo_sessions
         SET created_at = clock_timestamp() - INTERVAL '3 hours',
             expires_at = clock_timestamp() - INTERVAL '1 second'
         WHERE id = $1",
    )
    .bind(d1_uuid)
    .execute(&pool)
    .await
    .expect("expire demo1");

    let expired_auth = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(format!("/api/v1/crates/{demo1_crate_id}"))
                .header(AUTHORIZATION, format!("Bearer {demo1_host_jwt}"))
                .body(Body::empty())
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(expired_auth.status(), StatusCode::UNAUTHORIZED);

    let cleaned = cleanup_expired_demo_sessions(&pool).await.expect("cleanup");
    assert!(cleaned >= 1);

    let remaining: i64 =
        sqlx::query_scalar("SELECT COUNT(*)::bigint FROM demo_sessions WHERE id = $1")
            .bind(d1_uuid)
            .fetch_one(&pool)
            .await
            .expect("count");
    assert_eq!(remaining, 0);
}
