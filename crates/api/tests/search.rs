use api::build_router;
use api::config::Config;
use api::state::AppState;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::Value;
use sqlx::postgres::PgPoolOptions;
use sqlx::PgPool;
use tower::ServiceExt;
use uuid::Uuid;

async fn setup() -> Option<(PgPool, AppState)> {
    let Ok(url) = std::env::var("DATABASE_URL") else {
        eprintln!("DATABASE_URL not set; skipping search integration tests");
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
    config.jwt_secret = "search-test-jwt-secret".to_string();
    config.key_encryption_secret = "search-test-key-secret".to_string();

    let state = AppState::new(pool.clone(), config);
    Some((pool, state))
}

async fn body_json(resp: axum::response::Response) -> Value {
    let bytes = resp.into_body().collect().await.expect("body").to_bytes();
    serde_json::from_slice(&bytes).expect("json")
}

struct TestProduct<'a> {
    slug: &'a str,
    name: &'a str,
    summary: &'a str,
    description: &'a str,
    category: &'a str,
    unit_price_amount: i64,
}

async fn insert_published_product(pool: &PgPool, vendor_id: Uuid, p: TestProduct<'_>) -> Uuid {
    let product_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO products (id, vendor_id, slug, name, summary, description, category, state, version)
         VALUES ($1, $2, $3, $4, $5, $6, $7, 'draft', 1)",
    )
    .bind(product_id)
    .bind(vendor_id)
    .bind(p.slug)
    .bind(p.name)
    .bind(p.summary)
    .bind(p.description)
    .bind(p.category)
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
    .expect("insert price version");

    sqlx::query(
        "INSERT INTO price_tiers (id, price_version_id, min_qty, unit_price_amount, currency)
         VALUES ($1, $2, 1, $3, 'USD')",
    )
    .bind(Uuid::new_v4())
    .bind(pv_id)
    .bind(p.unit_price_amount)
    .execute(pool)
    .await
    .expect("insert price tier");

    sqlx::query(
        "UPDATE price_versions SET state = 'published', published_at = clock_timestamp() WHERE id = $1",
    )
    .bind(pv_id)
    .execute(pool)
    .await
    .expect("publish price version");

    sqlx::query(
        "UPDATE products SET state = 'published', active_price_version_id = $1 WHERE id = $2",
    )
    .bind(pv_id)
    .bind(product_id)
    .execute(pool)
    .await
    .expect("publish product");

    product_id
}

async fn create_test_vendor(pool: &PgPool, tag: &str) -> Uuid {
    let suffix = Uuid::new_v4().simple().to_string();
    let user_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO users (id, email, password_hash, display_name)
         VALUES ($1, $2, 'not-a-real-hash', $3)",
    )
    .bind(user_id)
    .bind(format!("search-{tag}-{suffix}@example.com"))
    .bind(format!("Search {tag}"))
    .execute(pool)
    .await
    .expect("insert user");

    let vendor_id = Uuid::new_v4();
    sqlx::query("INSERT INTO vendors (id, owner_user_id, slug, name) VALUES ($1, $2, $3, $4)")
        .bind(vendor_id)
        .bind(user_id)
        .bind(format!("vnd-{tag}-{suffix}"))
        .bind(format!("Vendor {tag}"))
        .execute(pool)
        .await
        .expect("insert vendor");
    vendor_id
}

#[tokio::test]
async fn ranked_search_trigram_and_bound_cursors() {
    let Some((pool, state)) = setup().await else {
        return;
    };
    let app = build_router(state);
    let tag = Uuid::new_v4().simple().to_string();
    let vendor_id = create_test_vendor(&pool, &tag).await;

    let token = format!("zephyr{tag}");
    // Name match should rank highest (weight A + trigram), then summary (weight B), then description (weight C).
    let desc_id = insert_published_product(
        &pool,
        vendor_id,
        TestProduct {
            slug: &format!("desc-{tag}"),
            name: &format!("Alpha Tool {tag}"),
            summary: "General utility suite",
            description: &format!("Deeply integrates with {token} for telemetry."),
            category: "observability",
            unit_price_amount: 3000,
        },
    )
    .await;
    let summary_id = insert_published_product(
        &pool,
        vendor_id,
        TestProduct {
            slug: &format!("sum-{tag}"),
            name: &format!("Beta Tool {tag}"),
            summary: &format!("Fast {token} runner for CI"),
            description: "Standard CI runner.",
            category: "cli-tools",
            unit_price_amount: 2000,
        },
    )
    .await;
    let name_id = insert_published_product(
        &pool,
        vendor_id,
        TestProduct {
            slug: &format!("name-{tag}"),
            name: &format!("{token} Studio"),
            summary: "Modern workspace",
            description: "Complete studio.",
            category: "cli-tools",
            unit_price_amount: 5000,
        },
    )
    .await;

    // 1. Weighted ranking check.
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(format!("/api/v1/search?q={token}&limit=2"))
                .body(Body::empty())
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(resp.status(), StatusCode::OK);
    let page1 = body_json(resp).await;
    let items1 = page1["items"].as_array().expect("items");
    assert_eq!(items1.len(), 2);
    assert_eq!(items1[0]["id"].as_str(), Some(name_id.to_string().as_str()));
    assert_eq!(
        items1[1]["id"].as_str(),
        Some(summary_id.to_string().as_str())
    );
    assert_eq!(page1["page"]["has_more"], true);
    let cursor = page1["page"]["next_cursor"].as_str().expect("cursor");

    // 2. Page 2 via opaque cursor returns the remaining description match.
    let resp2 = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(format!("/api/v1/search?q={token}&limit=2&cursor={cursor}"))
                .body(Body::empty())
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(resp2.status(), StatusCode::OK);
    let page2 = body_json(resp2).await;
    let items2 = page2["items"].as_array().expect("items");
    assert_eq!(items2.len(), 1);
    assert_eq!(items2[0]["id"].as_str(), Some(desc_id.to_string().as_str()));
    assert_eq!(page2["page"]["has_more"], false);

    // 3. Cursor bound to query: reusing cursor with different q or category returns 400 INVALID_CURSOR.
    let mismatch_q = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(format!("/api/v1/search?q=other&cursor={cursor}"))
                .body(Body::empty())
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(mismatch_q.status(), StatusCode::BAD_REQUEST);
    let err_q = body_json(mismatch_q).await;
    assert_eq!(err_q["code"], "INVALID_CURSOR");

    let mismatch_cat = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(format!(
                    "/api/v1/search?q={token}&category=cli-tools&cursor={cursor}"
                ))
                .body(Body::empty())
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(mismatch_cat.status(), StatusCode::BAD_REQUEST);

    // 4. Trigram typo matching on product name (drop one char from unique token).
    let typo = format!("zephr{tag}");
    let typo_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(format!("/api/v1/search?q={typo}"))
                .body(Body::empty())
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(typo_resp.status(), StatusCode::OK);
    let typo_body = body_json(typo_resp).await;
    let typo_ids: Vec<&str> = typo_body["items"]
        .as_array()
        .expect("items")
        .iter()
        .filter_map(|v| v["id"].as_str())
        .collect();
    assert!(
        typo_ids.contains(&name_id.to_string().as_str()),
        "trigram search should match {name_id} for typo '{typo}', got {typo_ids:?}"
    );

    // 5. Missing/blank q returns 422.
    let empty_q = app
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/api/v1/search?q=%20%20")
                .body(Body::empty())
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(empty_q.status(), StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn facets_price_sorting_and_sort_bound_cursors() {
    let Some((pool, state)) = setup().await else {
        return;
    };
    let app = build_router(state);
    let tag = Uuid::new_v4().simple().to_string();
    let vendor_id = create_test_vendor(&pool, &tag).await;
    let token = format!("nimbus{tag}");

    let cheap_id = insert_published_product(
        &pool,
        vendor_id,
        TestProduct {
            slug: &format!("cheap-{tag}"),
            name: &format!("{token} Lite"),
            summary: "Entry tier",
            description: "Entry tier tool.",
            category: "cli-tools",
            unit_price_amount: 1200,
        },
    )
    .await;
    let mid_id = insert_published_product(
        &pool,
        vendor_id,
        TestProduct {
            slug: &format!("mid-{tag}"),
            name: &format!("{token} Core"),
            summary: "Standard tier",
            description: "Core tier tool.",
            category: "cli-tools",
            unit_price_amount: 2500,
        },
    )
    .await;
    let pricey_id = insert_published_product(
        &pool,
        vendor_id,
        TestProduct {
            slug: &format!("pricey-{tag}"),
            name: &format!("{token} Enterprise"),
            summary: "Full suite",
            description: "Enterprise tier tool.",
            category: "observability",
            unit_price_amount: 8900,
        },
    )
    .await;

    // 1. Price ascending with limit=2 and facet counts.
    let asc1_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(format!("/api/v1/search?q={token}&sort=price_asc&limit=2"))
                .body(Body::empty())
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(asc1_resp.status(), StatusCode::OK);
    let asc1 = body_json(asc1_resp).await;
    let asc1_items = asc1["items"].as_array().expect("items");
    assert_eq!(asc1_items.len(), 2);
    assert_eq!(
        asc1_items[0]["id"].as_str(),
        Some(cheap_id.to_string().as_str())
    );
    assert_eq!(
        asc1_items[1]["id"].as_str(),
        Some(mid_id.to_string().as_str())
    );
    assert_eq!(asc1["page"]["has_more"], true);

    let facets = asc1["facets"]["categories"].as_array().expect("facets");
    assert_eq!(facets.len(), 2);
    assert_eq!(facets[0]["value"], "cli-tools");
    assert_eq!(facets[0]["count"], 2);
    assert_eq!(facets[1]["value"], "observability");
    assert_eq!(facets[1]["count"], 1);

    let asc_cursor = asc1["page"]["next_cursor"].as_str().expect("cursor");

    // 2. Page 2 of price_asc returns pricey_id.
    let asc2_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(format!(
                    "/api/v1/search?q={token}&sort=price_asc&limit=2&cursor={asc_cursor}"
                ))
                .body(Body::empty())
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(asc2_resp.status(), StatusCode::OK);
    let asc2 = body_json(asc2_resp).await;
    let asc2_items = asc2["items"].as_array().expect("items");
    assert_eq!(asc2_items.len(), 1);
    assert_eq!(
        asc2_items[0]["id"].as_str(),
        Some(pricey_id.to_string().as_str())
    );
    assert_eq!(asc2["page"]["has_more"], false);

    // 3. Reusing price_asc cursor with price_desc fails with 400 INVALID_CURSOR.
    let mismatch_sort = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(format!(
                    "/api/v1/search?q={token}&sort=price_desc&cursor={asc_cursor}"
                ))
                .body(Body::empty())
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(mismatch_sort.status(), StatusCode::BAD_REQUEST);
    let mismatch_body = body_json(mismatch_sort).await;
    assert_eq!(mismatch_body["code"], "INVALID_CURSOR");

    // 4. Price descending orders pricey -> mid -> cheap, and facets stay unfiltered when category is set.
    let desc_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(format!(
                    "/api/v1/search?q={token}&category=cli-tools&sort=price_desc"
                ))
                .body(Body::empty())
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(desc_resp.status(), StatusCode::OK);
    let desc = body_json(desc_resp).await;
    let desc_items = desc["items"].as_array().expect("items");
    assert_eq!(desc_items.len(), 2);
    assert_eq!(
        desc_items[0]["id"].as_str(),
        Some(mid_id.to_string().as_str())
    );
    assert_eq!(
        desc_items[1]["id"].as_str(),
        Some(cheap_id.to_string().as_str())
    );
    assert_eq!(
        desc["facets"]["categories"]
            .as_array()
            .expect("facets")
            .len(),
        2
    );

    // 5. Invalid sort returns 422.
    let bad_sort = app
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(format!("/api/v1/search?q={token}&sort=popular"))
                .body(Body::empty())
                .expect("req"),
        )
        .await
        .expect("resp");
    assert_eq!(bad_sort.status(), StatusCode::UNPROCESSABLE_ENTITY);
}
