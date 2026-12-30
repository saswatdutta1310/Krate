use sqlx::postgres::PgPoolOptions;
use sqlx::PgPool;
use uuid::Uuid;

async fn setup_pool() -> Option<PgPool> {
    let Ok(url) = std::env::var("DATABASE_URL") else {
        eprintln!("DATABASE_URL not set; skipping db constraint tests");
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

    Some(pool)
}

async fn seed_user_vendor_product(
    pool: &PgPool,
    demo_id: Option<Uuid>,
    suffix: &str,
) -> (Uuid, Uuid, Uuid, Uuid) {
    let user_id = Uuid::new_v4();
    let vendor_id = Uuid::new_v4();
    let product_id = Uuid::new_v4();
    let price_version_id = Uuid::new_v4();

    sqlx::query(
        "INSERT INTO users (id, demo_id, email, password_hash, display_name)
         VALUES ($1, $2, $3, 'argon2id$hash', 'Test User')",
    )
    .bind(user_id)
    .bind(demo_id)
    .bind(format!("user-{suffix}@example.com"))
    .execute(pool)
    .await
    .expect("insert user");

    sqlx::query(
        "INSERT INTO vendors (id, demo_id, owner_user_id, slug, name)
         VALUES ($1, $2, $3, $4, 'Test Vendor')",
    )
    .bind(vendor_id)
    .bind(demo_id)
    .bind(user_id)
    .bind(format!("vendor-{suffix}"))
    .execute(pool)
    .await
    .expect("insert vendor");

    sqlx::query(
        "INSERT INTO products (id, demo_id, vendor_id, slug, name, summary, description, category, state)
         VALUES ($1, $2, $3, $4, 'Test Tool', 'Short summary', 'Full description', 'cli', 'published')",
    )
    .bind(product_id)
    .bind(demo_id)
    .bind(vendor_id)
    .bind(format!("product-{suffix}"))
    .execute(pool)
    .await
    .expect("insert product");

    sqlx::query(
        "INSERT INTO price_versions (id, product_id, version, state)
         VALUES ($1, $2, 1, 'draft')",
    )
    .bind(price_version_id)
    .bind(product_id)
    .execute(pool)
    .await
    .expect("insert draft price_version");

    sqlx::query(
        "INSERT INTO price_tiers (id, price_version_id, min_qty, unit_price_amount, currency)
         VALUES ($1, $2, 1, 2000, 'USD')",
    )
    .bind(Uuid::new_v4())
    .bind(price_version_id)
    .execute(pool)
    .await
    .expect("insert tier");

    sqlx::query(
        "UPDATE price_versions SET state = 'published', published_at = clock_timestamp() WHERE id = $1",
    )
    .bind(price_version_id)
    .execute(pool)
    .await
    .expect("publish price_version");

    (user_id, vendor_id, product_id, price_version_id)
}

#[tokio::test]
async fn demo_scoping_and_unique_email_constraints() {
    let Some(pool) = setup_pool().await else {
        return;
    };

    let demo_a = Uuid::new_v4();
    let demo_b = Uuid::new_v4();
    for demo_id in [demo_a, demo_b] {
        sqlx::query(
            "INSERT INTO demo_sessions (id, expires_at) VALUES ($1, clock_timestamp() + INTERVAL '1 hour')",
        )
        .bind(demo_id)
        .execute(&pool)
        .await
        .expect("insert demo session");
    }

    let email = format!("scoped-{}@example.com", Uuid::new_v4());
    sqlx::query(
        "INSERT INTO users (id, demo_id, email, password_hash, display_name)
         VALUES ($1, NULL, $2, 'hash', 'Real User')",
    )
    .bind(Uuid::new_v4())
    .bind(&email)
    .execute(&pool)
    .await
    .expect("insert non-demo user");

    let dup_real = sqlx::query(
        "INSERT INTO users (id, demo_id, email, password_hash, display_name)
         VALUES ($1, NULL, $2, 'hash', 'Dup Real')",
    )
    .bind(Uuid::new_v4())
    .bind(&email)
    .execute(&pool)
    .await;
    assert!(dup_real.is_err(), "duplicate NULL demo_id email must fail");

    sqlx::query(
        "INSERT INTO users (id, demo_id, email, password_hash, display_name)
         VALUES ($1, $2, $3, 'hash', 'Demo A User')",
    )
    .bind(Uuid::new_v4())
    .bind(demo_a)
    .bind(&email)
    .execute(&pool)
    .await
    .expect("same email in demo_a allowed");

    sqlx::query(
        "INSERT INTO users (id, demo_id, email, password_hash, display_name)
         VALUES ($1, $2, $3, 'hash', 'Demo B User')",
    )
    .bind(Uuid::new_v4())
    .bind(demo_b)
    .bind(&email)
    .execute(&pool)
    .await
    .expect("same email in demo_b allowed");
}

#[tokio::test]
async fn published_price_versions_and_tiers_are_immutable() {
    let Some(pool) = setup_pool().await else {
        return;
    };

    let suffix = Uuid::new_v4().simple().to_string();
    let (_, _, _, price_version_id) = seed_user_vendor_product(&pool, None, &suffix).await;

    let update_pv = sqlx::query("UPDATE price_versions SET version = 2 WHERE id = $1")
        .bind(price_version_id)
        .execute(&pool)
        .await;
    assert!(
        update_pv.is_err(),
        "published price_version update must fail"
    );

    let insert_tier = sqlx::query(
        "INSERT INTO price_tiers (id, price_version_id, min_qty, unit_price_amount, currency)
         VALUES ($1, $2, 5, 1500, 'USD')",
    )
    .bind(Uuid::new_v4())
    .bind(price_version_id)
    .execute(&pool)
    .await;
    assert!(
        insert_tier.is_err(),
        "inserting tier on published price_version must fail"
    );

    let bad_amount = sqlx::query(
        "INSERT INTO price_tiers (id, price_version_id, min_qty, unit_price_amount, currency)
         VALUES ($1, $2, 1, 0, 'USD')",
    )
    .bind(Uuid::new_v4())
    .bind(Uuid::new_v4())
    .execute(&pool)
    .await;
    assert!(bad_amount.is_err(), "zero unit_price_amount must fail");
}

#[tokio::test]
async fn inventory_ledger_is_strictly_append_only() {
    let Some(pool) = setup_pool().await else {
        return;
    };

    let suffix = Uuid::new_v4().simple().to_string();
    let (_, _, product_id, _) = seed_user_vendor_product(&pool, None, &suffix).await;

    let zero_delta = sqlx::query(
        "INSERT INTO inventory_ledger (product_id, delta, reason, reference_id)
         VALUES ($1, 0, 'VENDOR_UPLOAD', 'ref-0')",
    )
    .bind(product_id)
    .execute(&pool)
    .await;
    assert!(zero_delta.is_err(), "delta = 0 must fail");

    let row_id: i64 = sqlx::query_scalar(
        "INSERT INTO inventory_ledger (product_id, delta, reason, reference_id)
         VALUES ($1, 5, 'VENDOR_UPLOAD', 'ref-1')
         RETURNING id",
    )
    .bind(product_id)
    .fetch_one(&pool)
    .await
    .expect("append ledger entry");

    let update_res = sqlx::query("UPDATE inventory_ledger SET delta = 10 WHERE id = $1")
        .bind(row_id)
        .execute(&pool)
        .await;
    assert!(update_res.is_err(), "updating inventory_ledger must fail");

    let delete_res = sqlx::query("DELETE FROM inventory_ledger WHERE id = $1")
        .bind(row_id)
        .execute(&pool)
        .await;
    assert!(
        delete_res.is_err(),
        "deleting from inventory_ledger must fail"
    );
}

#[tokio::test]
async fn crate_bounds_active_seat_uniqueness_and_promise_checks() {
    let Some(pool) = setup_pool().await else {
        return;
    };

    let suffix = Uuid::new_v4().simple().to_string();
    let (user_id, _, product_id, price_version_id) =
        seed_user_vendor_product(&pool, None, &suffix).await;

    let too_many_seats = sqlx::query(
        "INSERT INTO crates (id, code, product_id, price_version_id, host_id, min_seats, max_seats, state, expires_at)
         VALUES ($1, '7K4M9P', $2, $3, $4, 2, 26, 'OPEN', clock_timestamp() + INTERVAL '24 hours')",
    )
    .bind(Uuid::new_v4())
    .bind(product_id)
    .bind(price_version_id)
    .bind(user_id)
    .execute(&pool)
    .await;
    assert!(too_many_seats.is_err(), "max_seats > 25 must fail");

    let too_long = sqlx::query(
        "INSERT INTO crates (id, code, product_id, price_version_id, host_id, min_seats, max_seats, state, expires_at)
         VALUES ($1, '7K4M9Q', $2, $3, $4, 2, 10, 'OPEN', clock_timestamp() + INTERVAL '49 hours')",
    )
    .bind(Uuid::new_v4())
    .bind(product_id)
    .bind(price_version_id)
    .bind(user_id)
    .execute(&pool)
    .await;
    assert!(too_long.is_err(), "duration > 48 hours must fail");

    let bad_code = sqlx::query(
        "INSERT INTO crates (id, code, product_id, price_version_id, host_id, min_seats, max_seats, state, expires_at)
         VALUES ($1, 'ILOU01', $2, $3, $4, 2, 10, 'OPEN', clock_timestamp() + INTERVAL '12 hours')",
    )
    .bind(Uuid::new_v4())
    .bind(product_id)
    .bind(price_version_id)
    .bind(user_id)
    .execute(&pool)
    .await;
    assert!(bad_code.is_err(), "non-Crockford base32 code must fail");

    let crate_id = Uuid::new_v4();
    let code = suffix
        .to_uppercase()
        .replace('0', "A")
        .replace('I', "B")
        .replace('L', "C")
        .replace('O', "D")
        .replace('U', "E")[..6]
        .to_string();
    sqlx::query(
        "INSERT INTO crates (id, code, product_id, price_version_id, host_id, min_seats, max_seats, state, expires_at)
         VALUES ($1, $2, $3, $4, $5, 2, 10, 'OPEN', clock_timestamp() + INTERVAL '12 hours')",
    )
    .bind(crate_id)
    .bind(&code)
    .bind(product_id)
    .bind(price_version_id)
    .bind(user_id)
    .execute(&pool)
    .await
    .expect("insert valid crate");

    let seat_one = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO crate_seats (id, crate_id, user_id, status)
         VALUES ($1, $2, $3, 'ACTIVE')",
    )
    .bind(seat_one)
    .bind(crate_id)
    .bind(user_id)
    .execute(&pool)
    .await
    .expect("insert first active seat");

    let dup_active = sqlx::query(
        "INSERT INTO crate_seats (id, crate_id, user_id, status)
         VALUES ($1, $2, $3, 'ACTIVE')",
    )
    .bind(Uuid::new_v4())
    .bind(crate_id)
    .bind(user_id)
    .execute(&pool)
    .await;
    assert!(
        dup_active.is_err(),
        "duplicate ACTIVE seat for same user must fail"
    );

    sqlx::query(
        "UPDATE crate_seats SET status = 'LEFT', left_at = clock_timestamp() WHERE id = $1",
    )
    .bind(seat_one)
    .execute(&pool)
    .await
    .expect("leave first seat");

    let seat_two = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO crate_seats (id, crate_id, user_id, status)
         VALUES ($1, $2, $3, 'ACTIVE')",
    )
    .bind(seat_two)
    .bind(crate_id)
    .bind(user_id)
    .execute(&pool)
    .await
    .expect("rejoin after leaving must succeed");

    let over_promise_order = sqlx::query(
        "INSERT INTO orders (id, crate_id, seat_id, user_id, authorized_amount, final_amount, currency)
         VALUES ($1, $2, $3, $4, 2000, 2500, 'USD')",
    )
    .bind(Uuid::new_v4())
    .bind(crate_id)
    .bind(seat_two)
    .bind(user_id)
    .execute(&pool)
    .await;
    assert!(
        over_promise_order.is_err(),
        "final_amount > authorized_amount must fail"
    );
}
