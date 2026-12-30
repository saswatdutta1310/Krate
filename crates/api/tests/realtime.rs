use std::time::Duration;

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

async fn setup_pool() -> Option<(PgPool, Config)> {
    let Ok(url) = std::env::var("DATABASE_URL") else {
        eprintln!("DATABASE_URL not set; skipping realtime integration tests");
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
    config.jwt_secret = "realtime-test-jwt-secret".to_string();
    config.key_encryption_secret = "realtime-test-key-secret".to_string();

    Some((pool, config))
}

async fn create_user(pool: &PgPool, tag: &str, secret: &str) -> (Uuid, String) {
    let suffix = Uuid::new_v4().simple().to_string();
    let user_id = Uuid::new_v4();
    let email = format!("rt-{tag}-{suffix}@example.com");
    sqlx::query(
        "INSERT INTO users (id, email, password_hash, display_name)
         VALUES ($1, $2, 'hash', $3)",
    )
    .bind(user_id)
    .bind(&email)
    .bind(format!("User {tag}"))
    .execute(pool)
    .await
    .expect("insert user");
    let jwt = issue_access_token(user_id, &email, secret, 900).expect("jwt");
    (user_id, jwt)
}

async fn seed_product(pool: &PgPool, owner_user_id: Uuid) -> Uuid {
    let suffix = Uuid::new_v4().simple().to_string();
    let vendor_id = Uuid::new_v4();
    sqlx::query("INSERT INTO vendors (id, owner_user_id, slug, name) VALUES ($1, $2, $3, 'V')")
        .bind(vendor_id)
        .bind(owner_user_id)
        .bind(format!("vnd-{suffix}"))
        .execute(pool)
        .await
        .expect("vendor");

    let product_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO products (id, vendor_id, slug, name, summary, description, category, state, version)
         VALUES ($1, $2, $3, 'RT Tool', 'Summary', 'Desc', 'cli-tools', 'draft', 1)",
    )
    .bind(product_id)
    .bind(vendor_id)
    .bind(format!("prd-{suffix}"))
    .execute(pool)
    .await
    .expect("product");

    let pv_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO price_versions (id, product_id, version, state, published_at)
         VALUES ($1, $2, 1, 'draft', NULL)",
    )
    .bind(pv_id)
    .bind(product_id)
    .execute(pool)
    .await
    .expect("pv");

    sqlx::query(
        "INSERT INTO price_tiers (id, price_version_id, min_qty, unit_price_amount, currency)
         VALUES ($1, $2, 1, 4000, 'USD')",
    )
    .bind(Uuid::new_v4())
    .bind(pv_id)
    .execute(pool)
    .await
    .expect("tier");

    sqlx::query(
        "UPDATE price_versions SET state = 'published', published_at = clock_timestamp() WHERE id = $1",
    )
    .bind(pv_id)
    .execute(pool)
    .await
    .expect("pub pv");

    sqlx::query(
        "UPDATE products SET state = 'published', active_price_version_id = $1 WHERE id = $2",
    )
    .bind(pv_id)
    .bind(product_id)
    .execute(pool)
    .await
    .expect("pub prd");

    for i in 0..3 {
        sqlx::query(
            "INSERT INTO license_keys (id, product_id, key_value, state)
             VALUES ($1, $2, $3, 'AVAILABLE')",
        )
        .bind(Uuid::new_v4())
        .bind(product_id)
        .bind(format!("enc:v1:rt-{suffix}-{i}"))
        .execute(pool)
        .await
        .expect("key");
    }

    product_id
}

async fn body_json(resp: axum::response::Response) -> Value {
    let bytes = resp.into_body().collect().await.expect("body").to_bytes();
    serde_json::from_slice(&bytes).expect("json")
}

async fn read_sse_until(
    body: &mut Body,
    needle: &str,
    timeout_dur: Duration,
) -> Result<String, String> {
    let mut acc = String::new();
    let deadline = tokio::time::Instant::now() + timeout_dur;
    loop {
        if acc.contains(needle) {
            return Ok(acc);
        }
        let now = tokio::time::Instant::now();
        if now >= deadline {
            return Err(format!("timed out waiting for '{needle}' in: {acc}"));
        }
        match tokio::time::timeout(deadline - now, body.frame()).await {
            Ok(Some(Ok(frame))) => {
                if let Some(data) = frame.data_ref() {
                    acc.push_str(&String::from_utf8_lossy(data));
                }
            }
            Ok(Some(Err(e))) => return Err(format!("body error: {e}")),
            Ok(None) => return Err(format!("stream ended before '{needle}': {acc}")),
            Err(_) => return Err(format!("timed out waiting for '{needle}' in: {acc}")),
        }
    }
}

#[tokio::test]
async fn audit_timeline_records_transitions_and_redacts_secrets() {
    let Some((pool, config)) = setup_pool().await else {
        return;
    };
    let secret = config.jwt_secret.clone();
    let state = AppState::new(pool.clone(), config);
    let app = build_router(state);

    let (host_id, host_jwt) = create_user(&pool, "aud-host", &secret).await;
    let (_, buyer_jwt) = create_user(&pool, "aud-buyer", &secret).await;
    let (_, outsider_jwt) = create_user(&pool, "aud-outsider", &secret).await;
    let product_id = seed_product(&pool, host_id).await;

    let create_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/crates")
                .header(AUTHORIZATION, format!("Bearer {host_jwt}"))
                .header("idempotency-key", format!("aud-c-{}", Uuid::new_v4()))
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

    // Buyer joins -> records seat.claimed + seat.authorized.
    let join_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!("/api/v1/crates/{crate_id}/join"))
                .header(AUTHORIZATION, format!("Bearer {buyer_jwt}"))
                .header("idempotency-key", format!("aud-j-{}", Uuid::new_v4()))
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({ "payment_method_token": "pm_tok_visa_4242" }).to_string(),
                ))
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(join_resp.status(), StatusCode::CREATED);

    // Insert an audit row containing sensitive keys/emails/tokens to verify read-side redaction.
    sqlx::query(
        "INSERT INTO audit_events (demo_id, actor_user_id, entity_type, entity_id, action, metadata)
         VALUES (NULL, $1, 'crate', $2, 'debug.check', $3)",
    )
    .bind(host_id)
    .bind(&crate_id)
    .bind(json!({
        "email": "secret-user@example.com",
        "license_key": "RAW-LICENSE-KEY-999",
        "payment_method_token": "pm_tok_secret_123",
        "safe_field": "visible"
    }))
    .execute(&pool)
    .await
    .expect("insert sensitive audit row");

    // Outsider is forbidden.
    let outsider_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(format!("/api/v1/crates/{crate_id}/audit"))
                .header(AUTHORIZATION, format!("Bearer {outsider_jwt}"))
                .body(Body::empty())
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(outsider_resp.status(), StatusCode::FORBIDDEN);

    // Host receives timeline with redacted metadata.
    let audit_resp = app
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(format!("/api/v1/crates/{crate_id}/audit"))
                .header(AUTHORIZATION, format!("Bearer {host_jwt}"))
                .body(Body::empty())
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(audit_resp.status(), StatusCode::OK);
    let body = body_json(audit_resp).await;
    let items = body["items"].as_array().expect("items");
    let actions: Vec<&str> = items.iter().filter_map(|i| i["action"].as_str()).collect();
    assert!(actions.contains(&"crate.created"));
    assert!(actions.contains(&"seat.claimed"));
    assert!(actions.contains(&"seat.authorized"));

    let debug_row = items
        .iter()
        .find(|i| i["action"] == "debug.check")
        .expect("debug row");
    assert_eq!(debug_row["metadata"]["email"], "[REDACTED_EMAIL]");
    assert_eq!(debug_row["metadata"]["license_key"], "[REDACTED]");
    assert_eq!(debug_row["metadata"]["payment_method_token"], "[REDACTED]");
    assert_eq!(debug_row["metadata"]["safe_field"], "visible");
}

#[tokio::test]
async fn sse_streams_across_two_instances_and_recovers_on_reconnect() {
    let Some((pool, config)) = setup_pool().await else {
        return;
    };
    let secret = config.jwt_secret.clone();

    // Two independent API instances sharing the same Postgres database.
    let state1 = AppState::new(pool.clone(), config.clone());
    let state2 = AppState::new(pool.clone(), config);
    let app1 = build_router(state1);
    let app2 = build_router(state2);

    // Allow PgListener tasks in both instances to finish CONNECT + LISTEN.
    tokio::time::sleep(Duration::from_millis(200)).await;

    let (host_id, host_jwt) = create_user(&pool, "sse-host", &secret).await;
    let (_, buyer_jwt) = create_user(&pool, "sse-buyer", &secret).await;
    let product_id = seed_product(&pool, host_id).await;

    // Create crate on Instance 1.
    let create_resp = app1
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/crates")
                .header(AUTHORIZATION, format!("Bearer {host_jwt}"))
                .header("idempotency-key", format!("sse-c-{}", Uuid::new_v4()))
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
    assert_eq!(create_resp.status(), StatusCode::CREATED);
    let crate_id = body_json(create_resp).await["id"]
        .as_str()
        .expect("id")
        .to_string();

    // Subscribe to SSE on Instance 2.
    let sse_resp = app2
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(format!("/api/v1/events/crates/{crate_id}"))
                .header(AUTHORIZATION, format!("Bearer {host_jwt}"))
                .body(Body::empty())
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(sse_resp.status(), StatusCode::OK);
    let mut sse_body = sse_resp.into_body();

    // Initial snapshot arrives with version 1.
    let init_chunk = read_sse_until(&mut sse_body, "\"version\":1", Duration::from_secs(3))
        .await
        .expect("initial snapshot");
    assert!(init_chunk.contains("event: crate.updated"));

    // Mutate crate on Instance 1 (buyer joins -> version 2 & 3).
    let join_resp = app1
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!("/api/v1/crates/{crate_id}/join"))
                .header(AUTHORIZATION, format!("Bearer {buyer_jwt}"))
                .header("idempotency-key", format!("sse-j-{}", Uuid::new_v4()))
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({ "payment_method_token": "pm_tok_visa_4242" }).to_string(),
                ))
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(join_resp.status(), StatusCode::CREATED);

    // Instance 2 receives the LISTEN/NOTIFY update for version 3.
    let live_chunk = read_sse_until(
        &mut sse_body,
        "\"authorized_seats\":1",
        Duration::from_secs(3),
    )
    .await
    .expect("cross-instance SSE update");
    assert!(live_chunk.contains("\"version\":3"));

    // Reconnect to Instance 2 with stale Last-Event-ID: 1 -> immediately receives latest version 3.
    let reconnect_resp = app2
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(format!("/api/v1/events/crates/{crate_id}"))
                .header(AUTHORIZATION, format!("Bearer {host_jwt}"))
                .header("last-event-id", "1")
                .body(Body::empty())
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(reconnect_resp.status(), StatusCode::OK);
    let mut reconnect_body = reconnect_resp.into_body();
    let gap_chunk = read_sse_until(&mut reconnect_body, "\"version\":3", Duration::from_secs(3))
        .await
        .expect("reconnect catch-up");
    assert!(gap_chunk.contains("id: 3"));
}
