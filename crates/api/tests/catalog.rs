use api::build_router;
use api::config::Config;
use api::state::AppState;
use axum::body::Body;
use axum::http::header::{AUTHORIZATION, CONTENT_TYPE, ETAG, IF_MATCH};
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use sqlx::postgres::PgPoolOptions;
use sqlx::PgPool;
use tower::ServiceExt;
use uuid::Uuid;

async fn setup() -> Option<(PgPool, AppState)> {
    let Ok(url) = std::env::var("DATABASE_URL") else {
        eprintln!("DATABASE_URL not set; skipping catalog integration tests");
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
    config.auth_rate_limit_per_minute = 200;
    config.jwt_secret = "catalog-test-jwt-secret".to_string();
    config.key_encryption_secret = "catalog-test-key-secret".to_string();

    let state = AppState::new(pool.clone(), config);
    Some((pool, state))
}

async fn body_json(resp: axum::response::Response) -> Value {
    let bytes = resp.into_body().collect().await.expect("body").to_bytes();
    serde_json::from_slice(&bytes).expect("json")
}

async fn register_vendor(app: &axum::Router, pool: &PgPool, tag: &str) -> (Uuid, String) {
    let suffix = Uuid::new_v4().simple().to_string();
    let email = format!("vendor-{tag}-{suffix}@example.com");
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
                        "display_name": format!("Vendor {tag}")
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

    let vendor_id = Uuid::new_v4();
    sqlx::query("INSERT INTO vendors (id, owner_user_id, slug, name) VALUES ($1, $2, $3, $4)")
        .bind(vendor_id)
        .bind(user_id)
        .bind(format!("vnd-{tag}-{suffix}"))
        .bind(format!("Vendor {tag}"))
        .execute(pool)
        .await
        .expect("insert vendor");

    (vendor_id, jwt)
}

#[tokio::test]
async fn vendor_ownership_enforced_across_crud_pricing_publish_and_keys() {
    let Some((pool, state)) = setup().await else {
        return;
    };
    let app = build_router(state);
    let (_, jwt_a) = register_vendor(&app, &pool, "a").await;
    let (_, jwt_b) = register_vendor(&app, &pool, "b").await;

    let slug = format!("tool-{}", Uuid::new_v4().simple());
    let create_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/vendor/products")
                .header(AUTHORIZATION, format!("Bearer {jwt_a}"))
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "slug": slug,
                        "name": "Owned Tool",
                        "summary": "Owned summary",
                        "description": "Owned full description",
                        "category": "cli"
                    })
                    .to_string(),
                ))
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(create_resp.status(), StatusCode::CREATED);
    let created = body_json(create_resp).await;
    let product_id = created["id"].as_str().expect("product id");

    // Vendor B cannot patch, add price-versions, publish, upload keys, or read inventory.
    let patch_b = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PATCH")
                .uri(format!("/api/v1/vendor/products/{product_id}"))
                .header(AUTHORIZATION, format!("Bearer {jwt_b}"))
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(json!({ "name": "Hijacked" }).to_string()))
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(patch_b.status(), StatusCode::FORBIDDEN);

    let pv_b = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!("/api/v1/vendor/products/{product_id}/price-versions"))
                .header(AUTHORIZATION, format!("Bearer {jwt_b}"))
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "tiers": [{ "min_qty": 1, "unit_price": { "amount": 1000, "currency": "USD" } }]
                    })
                    .to_string(),
                ))
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(pv_b.status(), StatusCode::FORBIDDEN);

    let pub_b = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!("/api/v1/vendor/products/{product_id}/publish"))
                .header(AUTHORIZATION, format!("Bearer {jwt_b}"))
                .body(Body::empty())
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(pub_b.status(), StatusCode::FORBIDDEN);

    let keys_b = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!("/api/v1/vendor/products/{product_id}/keys"))
                .header(AUTHORIZATION, format!("Bearer {jwt_b}"))
                .header("idempotency-key", format!("idem-{}", Uuid::new_v4()))
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(json!({ "keys": ["KEY-1"] }).to_string()))
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(keys_b.status(), StatusCode::FORBIDDEN);

    let inv_b = app
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(format!("/api/v1/vendor/products/{product_id}/inventory"))
                .header(AUTHORIZATION, format!("Bearer {jwt_b}"))
                .body(Body::empty())
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(inv_b.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn optimistic_concurrency_returns_409_on_stale_version() {
    let Some((pool, state)) = setup().await else {
        return;
    };
    let app = build_router(state);
    let (_, jwt) = register_vendor(&app, &pool, "occ").await;

    let slug = format!("occ-{}", Uuid::new_v4().simple());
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
                        "slug": slug,
                        "name": "OCC Tool",
                        "summary": "OCC summary",
                        "description": "OCC description",
                        "category": "cli"
                    })
                    .to_string(),
                ))
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(create_resp.status(), StatusCode::CREATED);
    assert_eq!(
        create_resp
            .headers()
            .get(ETAG)
            .and_then(|v| v.to_str().ok()),
        Some("\"1\"")
    );
    let created = body_json(create_resp).await;
    let product_id = created["id"].as_str().expect("id");

    // Update with current If-Match "1" -> 200, version becomes 2.
    let ok_patch = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PATCH")
                .uri(format!("/api/v1/vendor/products/{product_id}"))
                .header(AUTHORIZATION, format!("Bearer {jwt}"))
                .header(IF_MATCH, "\"1\"")
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(json!({ "name": "OCC Tool v2" }).to_string()))
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(ok_patch.status(), StatusCode::OK);
    assert_eq!(
        ok_patch.headers().get(ETAG).and_then(|v| v.to_str().ok()),
        Some("\"2\"")
    );

    // Stale If-Match "1" -> 409 Conflict.
    let stale_header_patch = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PATCH")
                .uri(format!("/api/v1/vendor/products/{product_id}"))
                .header(AUTHORIZATION, format!("Bearer {jwt}"))
                .header(IF_MATCH, "\"1\"")
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(json!({ "name": "Stale" }).to_string()))
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(stale_header_patch.status(), StatusCode::CONFLICT);
    let stale_body = body_json(stale_header_patch).await;
    assert_eq!(stale_body["code"], "VERSION_CONFLICT");

    // Stale body version: 1 -> 409 Conflict.
    let stale_body_patch = app
        .oneshot(
            Request::builder()
                .method("PATCH")
                .uri(format!("/api/v1/vendor/products/{product_id}"))
                .header(AUTHORIZATION, format!("Bearer {jwt}"))
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({ "name": "Stale Body", "version": 1 }).to_string(),
                ))
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(stale_body_patch.status(), StatusCode::CONFLICT);
}

#[tokio::test]
async fn publish_encrypted_keys_and_keyset_pagination() {
    let Some((pool, state)) = setup().await else {
        return;
    };
    let app = build_router(state);
    let (vendor_id, jwt) = register_vendor(&app, &pool, "pub").await;

    let mut product_ids = Vec::new();
    for idx in 0..3 {
        let slug = format!("pub-{idx}-{}", Uuid::new_v4().simple());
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
                            "slug": slug,
                            "name": format!("Forge Tool {idx}"),
                            "summary": "Fast profiler",
                            "description": "Detailed description",
                            "category": "cli-tools"
                        })
                        .to_string(),
                    ))
                    .expect("req"),
            )
            .await
            .expect("resp");
        let created = body_json(create_resp).await;
        let pid = created["id"].as_str().expect("id").to_string();

        // Draft product is hidden from public detail.
        let hidden = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("GET")
                    .uri(format!("/api/v1/catalog/products/{pid}"))
                    .body(Body::empty())
                    .expect("req"),
            )
            .await
            .expect("resp");
        assert_eq!(hidden.status(), StatusCode::NOT_FOUND);

        let pv_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri(format!("/api/v1/vendor/products/{pid}/price-versions"))
                    .header(AUTHORIZATION, format!("Bearer {jwt}"))
                    .header(CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        json!({
                            "tiers": [
                                { "min_qty": 1, "unit_price": { "amount": 4900, "currency": "USD" } },
                                { "min_qty": 5, "unit_price": { "amount": 3900, "currency": "USD" } }
                            ]
                        })
                        .to_string(),
                    ))
                    .expect("req"),
            )
            .await
            .expect("resp");
        assert_eq!(pv_resp.status(), StatusCode::CREATED);

        let pub_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri(format!("/api/v1/vendor/products/{pid}/publish"))
                    .header(AUTHORIZATION, format!("Bearer {jwt}"))
                    .body(Body::empty())
                    .expect("req"),
            )
            .await
            .expect("resp");
        assert_eq!(pub_resp.status(), StatusCode::OK);
        product_ids.push(pid);
    }

    // Upload encrypted license keys with idempotency.
    let first_pid = &product_ids[0];
    let idem_key = format!("idem-keys-{}", Uuid::new_v4());
    let key_payload = json!({ "keys": ["FORGE-AAA-111", "FORGE-BBB-222"] }).to_string();

    let upload_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!("/api/v1/vendor/products/{first_pid}/keys"))
                .header(AUTHORIZATION, format!("Bearer {jwt}"))
                .header("idempotency-key", &idem_key)
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(key_payload.clone()))
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(upload_resp.status(), StatusCode::CREATED);
    let upload_body = body_json(upload_resp).await;
    assert_eq!(upload_body["added_count"], 2);
    assert_eq!(upload_body["available_keys"], 2);

    // Verify stored key_value is encrypted, not plaintext.
    let stored_val: String =
        sqlx::query_scalar("SELECT key_value FROM license_keys WHERE product_id = $1 LIMIT 1")
            .bind(Uuid::parse_str(first_pid).expect("uuid"))
            .fetch_one(&pool)
            .await
            .expect("stored key");
    assert!(stored_val.starts_with("enc:v1:"));
    assert!(!stored_val.contains("FORGE-AAA-111"));

    // Replay with same Idempotency-Key + same body returns cached 201.
    let replay_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!("/api/v1/vendor/products/{first_pid}/keys"))
                .header(AUTHORIZATION, format!("Bearer {jwt}"))
                .header("idempotency-key", &idem_key)
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(key_payload))
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(replay_resp.status(), StatusCode::CREATED);

    // Same Idempotency-Key + different body -> 422.
    let mismatch_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!("/api/v1/vendor/products/{first_pid}/keys"))
                .header(AUTHORIZATION, format!("Bearer {jwt}"))
                .header("idempotency-key", &idem_key)
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(json!({ "keys": ["FORGE-CCC-333"] }).to_string()))
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(mismatch_resp.status(), StatusCode::UNPROCESSABLE_ENTITY);

    // Keyset cursor pagination over vendor's 3 published products (limit=2 -> page 1 has 2, page 2 has 1).
    let page1_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(format!(
                    "/api/v1/catalog/products?limit=2&vendor_id={vendor_id}"
                ))
                .body(Body::empty())
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(page1_resp.status(), StatusCode::OK);
    let page1 = body_json(page1_resp).await;
    assert_eq!(page1["items"].as_array().expect("items").len(), 2);
    assert_eq!(page1["page"]["has_more"], true);
    let cursor = page1["page"]["next_cursor"].as_str().expect("cursor");

    let page2_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(format!(
                    "/api/v1/catalog/products?limit=2&vendor_id={vendor_id}&cursor={cursor}"
                ))
                .body(Body::empty())
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(page2_resp.status(), StatusCode::OK);
    let page2 = body_json(page2_resp).await;
    assert_eq!(page2["items"].as_array().expect("items").len(), 1);
    assert_eq!(page2["page"]["has_more"], false);

    // Search endpoint finds published product.
    let search_resp = app
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/api/v1/search?q=Forge&category=cli-tools")
                .body(Body::empty())
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(search_resp.status(), StatusCode::OK);
    let search_body = body_json(search_resp).await;
    assert!(!search_body["items"].as_array().expect("items").is_empty());
}
