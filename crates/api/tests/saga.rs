use std::sync::Arc;

use api::config::Config;
use api::crates::worker::{expire_unfilled_crates, lock_filled_and_due_crates};
use api::state::AppState;
use domain::Money as PspMoney;
use mock_psp::MockPsp;
use psp::{AuthorizeRequest, PaymentProvider};
use sqlx::postgres::PgPoolOptions;
use sqlx::PgPool;
use uuid::Uuid;

async fn setup_pool() -> Option<PgPool> {
    let Ok(url) = std::env::var("DATABASE_URL") else {
        eprintln!("DATABASE_URL not set; skipping saga integration tests");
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
    Some(pool)
}

async fn seed_crate_fixture(
    pool: &PgPool,
    min_seats: i32,
    max_seats: i32,
    expires_offset_secs: i64,
    seat_states: &[&str],
) -> (Uuid, Uuid, Vec<Uuid>) {
    let suffix = Uuid::new_v4().simple().to_string();
    let host_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO users (id, email, password_hash, display_name)
         VALUES ($1, $2, 'hash', 'Host')",
    )
    .bind(host_id)
    .bind(format!("saga-host-{suffix}@example.com"))
    .execute(pool)
    .await
    .expect("host");

    let vendor_id = Uuid::new_v4();
    sqlx::query("INSERT INTO vendors (id, owner_user_id, slug, name) VALUES ($1, $2, $3, 'V')")
        .bind(vendor_id)
        .bind(host_id)
        .bind(format!("vnd-{suffix}"))
        .execute(pool)
        .await
        .expect("vendor");

    let product_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO products (id, vendor_id, slug, name, summary, description, category, state, version)
         VALUES ($1, $2, $3, 'Saga Tool', 'Summary', 'Desc', 'cli-tools', 'draft', 1)",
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
         VALUES ($1, $2, 1, 5000, 'USD'), ($3, $2, $4, 3000, 'USD')",
    )
    .bind(Uuid::new_v4())
    .bind(pv_id)
    .bind(Uuid::new_v4())
    .bind(max_seats.max(2))
    .execute(pool)
    .await
    .expect("tiers");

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

    let crate_id = Uuid::new_v4();
    let code = format!(
        "{:06}",
        u32::from_be_bytes([
            suffix.as_bytes()[0],
            suffix.as_bytes()[1],
            suffix.as_bytes()[2],
            suffix.as_bytes()[3]
        ]) % 900_000
            + 100_000
    );
    sqlx::query(
        "INSERT INTO crates (
            id, demo_id, code, product_id, price_version_id, host_id,
            min_seats, max_seats, state, version, created_at, expires_at
         )
         VALUES (
            $1, NULL, $2, $3, $4, $5,
            $6, $7, 'OPEN', 1,
            clock_timestamp() - INTERVAL '2 hours',
            clock_timestamp() + ($8 * INTERVAL '1 second')
         )",
    )
    .bind(crate_id)
    .bind(code)
    .bind(product_id)
    .bind(pv_id)
    .bind(host_id)
    .bind(min_seats)
    .bind(max_seats)
    .bind(expires_offset_secs)
    .execute(pool)
    .await
    .expect("crate");

    let mut payment_ids = Vec::new();
    for (i, pstate) in seat_states.iter().enumerate() {
        let uid = Uuid::new_v4();
        sqlx::query(
            "INSERT INTO users (id, email, password_hash, display_name)
             VALUES ($1, $2, 'hash', 'Buyer')",
        )
        .bind(uid)
        .bind(format!("saga-b-{i}-{suffix}@example.com"))
        .execute(pool)
        .await
        .expect("buyer");

        let key_id = Uuid::new_v4();
        sqlx::query(
            "INSERT INTO license_keys (id, product_id, key_value, state)
             VALUES ($1, $2, $3, 'AVAILABLE')",
        )
        .bind(key_id)
        .bind(product_id)
        .bind(format!("enc:v1:saga-{suffix}-{i}"))
        .execute(pool)
        .await
        .expect("key");

        let seat_id = Uuid::new_v4();
        sqlx::query(
            "INSERT INTO crate_seats (id, demo_id, crate_id, user_id, status)
             VALUES ($1, NULL, $2, $3, 'ACTIVE')",
        )
        .bind(seat_id)
        .bind(crate_id)
        .bind(uid)
        .execute(pool)
        .await
        .expect("seat");

        sqlx::query(
            "UPDATE license_keys SET state = 'RESERVED', reserved_seat_id = $2 WHERE id = $1",
        )
        .bind(key_id)
        .bind(seat_id)
        .execute(pool)
        .await
        .expect("res key");

        sqlx::query("UPDATE crate_seats SET license_key_id = $2 WHERE id = $1")
            .bind(seat_id)
            .bind(key_id)
            .execute(pool)
            .await
            .expect("link key");

        let order_id = Uuid::new_v4();
        sqlx::query(
            "INSERT INTO orders (id, demo_id, crate_id, seat_id, user_id, authorized_amount, currency)
             VALUES ($1, NULL, $2, $3, $4, 5000, 'USD')",
        )
        .bind(order_id)
        .bind(crate_id)
        .bind(seat_id)
        .bind(uid)
        .execute(pool)
        .await
        .expect("order");

        let payment_id = Uuid::new_v4();
        let psp_id = if *pstate == "AUTHORIZED" {
            Some(format!("psp_{payment_id}"))
        } else {
            None
        };
        sqlx::query(
            "INSERT INTO payments (
                id, demo_id, order_id, psp_payment_id, state, authorized_amount, currency, outbound_idempotency_key
             )
             VALUES ($1, NULL, $2, $3, $4, 5000, 'USD', $5)",
        )
        .bind(payment_id)
        .bind(order_id)
        .bind(psp_id)
        .bind(*pstate)
        .bind(format!("authorize:{payment_id}"))
        .execute(pool)
        .await
        .expect("payment");

        payment_ids.push(payment_id);
    }

    (crate_id, product_id, payment_ids)
}

#[tokio::test]
async fn locks_filled_and_due_crates_respecting_grace_period() {
    let Some(pool) = setup_pool().await else {
        return;
    };

    // 1. Filled crate (authorized == max_seats) locks immediately even before deadline.
    let (filled_id, _, _) =
        seed_crate_fixture(&pool, 2, 2, 3600, &["AUTHORIZED", "AUTHORIZED"]).await;

    // 2. Due crate with >= min_seats and an in-flight AUTHORIZING seat within 60s grace stays OPEN.
    let (grace_id, _, _) = seed_crate_fixture(
        &pool,
        2,
        3,
        -10,
        &["AUTHORIZED", "AUTHORIZED", "AUTHORIZING"],
    )
    .await;

    // 3. Due crate with >= min_seats and past 60s grace locks.
    let (due_id, _, _) = seed_crate_fixture(&pool, 2, 3, -90, &["AUTHORIZED", "AUTHORIZED"]).await;

    let locked = lock_filled_and_due_crates(&pool).await.expect("lock");
    assert!(locked.contains(&filled_id));
    assert!(locked.contains(&due_id));
    assert!(!locked.contains(&grace_id));

    let grace_state: String = sqlx::query_scalar("SELECT state FROM crates WHERE id = $1")
        .bind(grace_id)
        .fetch_one(&pool)
        .await
        .expect("state");
    assert_eq!(grace_state, "OPEN");
}

#[tokio::test]
async fn expires_unfilled_crates_and_voids_holds() {
    let Some(pool) = setup_pool().await else {
        return;
    };
    let psp = Arc::new(MockPsp::with_webhook_secret("whsec_saga"));
    let mut config = Config::from_env().expect("config");
    config.jwt_secret = "saga-jwt".into();
    config.key_encryption_secret = "saga-key".into();
    let state = AppState::with_psp(pool.clone(), config, psp.clone());

    let (crate_id, product_id, payment_ids) =
        seed_crate_fixture(&pool, 3, 5, -90, &["AUTHORIZED"]).await;

    // Authorize the payment on MockPsp so void() succeeds against real MockPsp state.
    let auth = psp
        .authorize(AuthorizeRequest {
            payment_method_token: "pm_tok_visa_4242".into(),
            amount: PspMoney::try_new(5000, "USD").expect("usd"),
            idempotency_key: format!("authorize:{}", payment_ids[0]),
            hold_ttl_seconds: None,
        })
        .await
        .expect("auth");
    sqlx::query("UPDATE payments SET psp_payment_id = $2 WHERE id = $1")
        .bind(payment_ids[0])
        .bind(&auth.psp_payment_id)
        .execute(&pool)
        .await
        .expect("set psp id");

    let expired = expire_unfilled_crates(&state).await.expect("expire");
    assert!(expired.contains(&crate_id));

    let cstate: String = sqlx::query_scalar("SELECT state FROM crates WHERE id = $1")
        .bind(crate_id)
        .fetch_one(&pool)
        .await
        .expect("state");
    assert_eq!(cstate, "EXPIRED");

    let pstate: String = sqlx::query_scalar("SELECT state FROM payments WHERE id = $1")
        .bind(payment_ids[0])
        .fetch_one(&pool)
        .await
        .expect("pstate");
    assert_eq!(pstate, "VOIDED");

    let avail: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint FROM license_keys WHERE product_id = $1 AND state = 'AVAILABLE'",
    )
    .bind(product_id)
    .fetch_one(&pool)
    .await
    .expect("avail");
    assert_eq!(avail, 1);
}
