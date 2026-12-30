use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use api::config::Config;
use api::crates::worker::{
    capture_locked_crates, expire_unfilled_crates, lock_filled_and_due_crates,
    unwind_failed_crates, void_late_authorizations,
};
use api::state::AppState;
use domain::Money as PspMoney;
use mock_psp::MockPsp;
use psp::{
    AuthorizeRequest, CaptureRequest, PaymentProvider, ProviderPayment, PspError, RefundRequest,
    VoidRequest,
};
use sqlx::postgres::PgPoolOptions;
use sqlx::PgPool;
use uuid::Uuid;

static SAGA_TEST_MUTEX: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

async fn setup_pool() -> Option<(PgPool, tokio::sync::MutexGuard<'static, ()>)> {
    let guard = SAGA_TEST_MUTEX.lock().await;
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
    Some((pool, guard))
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
    let Some((pool, _guard)) = setup_pool().await else {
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
    let Some((pool, _guard)) = setup_pool().await else {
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

#[tokio::test]
async fn partial_capture_above_minimum_completes_and_issues_keys_once() {
    let Some((pool, _guard)) = setup_pool().await else {
        return;
    };
    let psp = Arc::new(MockPsp::with_webhook_secret("whsec_saga"));
    let mut config = Config::from_env().expect("config");
    config.jwt_secret = "saga-jwt".into();
    config.key_encryption_secret = "saga-key".into();
    let state = AppState::with_psp(pool.clone(), config, psp.clone());

    let (crate_id, product_id, payment_ids) = seed_crate_fixture(
        &pool,
        2,
        3,
        3600,
        &["AUTHORIZED", "AUTHORIZED", "AUTHORIZED"],
    )
    .await;

    for pid in &payment_ids {
        let auth = psp
            .authorize(AuthorizeRequest {
                payment_method_token: "pm_tok_visa_4242".into(),
                amount: PspMoney::try_new(5000, "USD").expect("usd"),
                idempotency_key: format!("authorize:{pid}"),
                hold_ttl_seconds: None,
            })
            .await
            .expect("auth");
        sqlx::query("UPDATE payments SET psp_payment_id = $2 WHERE id = $1")
            .bind(pid)
            .bind(&auth.psp_payment_id)
            .execute(&pool)
            .await
            .expect("set psp id");
    }

    lock_filled_and_due_crates(&pool).await.expect("lock");

    // Decline only payment_ids[0] capture so 2 of 3 seats capture (>= min_seats = 2).
    let psp_id0: String = sqlx::query_scalar("SELECT psp_payment_id FROM payments WHERE id = $1")
        .bind(payment_ids[0])
        .fetch_one(&pool)
        .await
        .expect("psp id");
    let test_psp = Arc::new(SagaFaultPsp {
        inner: psp.clone(),
        decline_capture_psp_id: Some(psp_id0),
        fail_next_refund: AtomicBool::new(false),
    });
    let state = AppState::with_psp(pool.clone(), state.config.clone(), test_psp);

    let settled = capture_locked_crates(&state).await.expect("capture");
    assert!(settled.contains(&crate_id));

    let cstate: String = sqlx::query_scalar("SELECT state FROM crates WHERE id = $1")
        .bind(crate_id)
        .fetch_one(&pool)
        .await
        .expect("state");
    assert_eq!(cstate, "COMPLETED");

    let issued_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint FROM license_keys WHERE product_id = $1 AND state = 'ISSUED'",
    )
    .bind(product_id)
    .fetch_one(&pool)
    .await
    .expect("issued");
    assert_eq!(issued_count, 2);

    let avail_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint FROM license_keys WHERE product_id = $1 AND state = 'AVAILABLE'",
    )
    .bind(product_id)
    .fetch_one(&pool)
    .await
    .expect("avail");
    assert_eq!(avail_count, 1);

    // Final price uses locked 3-seat tier (3000), not 2-seat price.
    let final_amount: i64 = sqlx::query_scalar(
        "SELECT final_amount FROM orders WHERE crate_id = $1 AND final_amount IS NOT NULL LIMIT 1",
    )
    .bind(crate_id)
    .fetch_one(&pool)
    .await
    .expect("final");
    assert_eq!(final_amount, 3000);
}

struct SagaFaultPsp {
    inner: Arc<MockPsp>,
    decline_capture_psp_id: Option<String>,
    fail_next_refund: AtomicBool,
}

impl PaymentProvider for SagaFaultPsp {
    fn authorize<'life0, 'async_trait>(
        &'life0 self,
        req: AuthorizeRequest,
    ) -> Pin<Box<dyn Future<Output = Result<ProviderPayment, PspError>> + Send + 'async_trait>>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(self.inner.authorize(req))
    }

    fn capture<'life0, 'async_trait>(
        &'life0 self,
        req: CaptureRequest,
    ) -> Pin<Box<dyn Future<Output = Result<ProviderPayment, PspError>> + Send + 'async_trait>>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            if self.decline_capture_psp_id.as_deref() == Some(req.psp_payment_id.as_str()) {
                return Err(PspError::Declined("targeted capture decline".into()));
            }
            self.inner.capture(req).await
        })
    }

    fn void<'life0, 'async_trait>(
        &'life0 self,
        req: VoidRequest,
    ) -> Pin<Box<dyn Future<Output = Result<ProviderPayment, PspError>> + Send + 'async_trait>>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(self.inner.void(req))
    }

    fn refund<'life0, 'async_trait>(
        &'life0 self,
        req: RefundRequest,
    ) -> Pin<Box<dyn Future<Output = Result<ProviderPayment, PspError>> + Send + 'async_trait>>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            if self.fail_next_refund.swap(false, Ordering::SeqCst) {
                return Err(PspError::Timeout);
            }
            self.inner.refund(req).await
        })
    }

    fn lookup<'life0, 'life1, 'async_trait>(
        &'life0 self,
        psp_payment_id: &'life1 str,
    ) -> Pin<Box<dyn Future<Output = Result<ProviderPayment, PspError>> + Send + 'async_trait>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(self.inner.lookup(psp_payment_id))
    }
}

#[tokio::test]
async fn partial_capture_below_minimum_unwinds_and_retries_failed_refund() {
    let Some((pool, _guard)) = setup_pool().await else {
        return;
    };
    let inner = Arc::new(MockPsp::with_webhook_secret("whsec_saga"));

    // 2 seats, min_seats = 2. Make seat 1 CAPTURED and seat 2 FAILED during CAPTURING.
    let (crate_id, product_id, payment_ids) =
        seed_crate_fixture(&pool, 2, 2, 3600, &["AUTHORIZED", "AUTHORIZED"]).await;

    for pid in &payment_ids {
        let auth = inner
            .authorize(AuthorizeRequest {
                payment_method_token: "pm_tok_visa_4242".into(),
                amount: PspMoney::try_new(5000, "USD").expect("usd"),
                idempotency_key: format!("authorize:{pid}"),
                hold_ttl_seconds: None,
            })
            .await
            .expect("auth");
        sqlx::query("UPDATE payments SET psp_payment_id = $2 WHERE id = $1")
            .bind(pid)
            .bind(&auth.psp_payment_id)
            .execute(&pool)
            .await
            .expect("set psp id");
    }

    let psp_id0: String = sqlx::query_scalar("SELECT psp_payment_id FROM payments WHERE id = $1")
        .bind(payment_ids[0])
        .fetch_one(&pool)
        .await
        .expect("psp id");

    let psp = Arc::new(SagaFaultPsp {
        inner: inner.clone(),
        decline_capture_psp_id: Some(psp_id0),
        fail_next_refund: AtomicBool::new(true),
    });
    let mut config = Config::from_env().expect("config");
    config.jwt_secret = "saga-jwt".into();
    config.key_encryption_secret = "saga-key".into();
    let state = AppState::with_psp(pool.clone(), config, psp);

    lock_filled_and_due_crates(&pool).await.expect("lock");
    capture_locked_crates(&state).await.expect("capture");

    let cstate: String = sqlx::query_scalar("SELECT state FROM crates WHERE id = $1")
        .bind(crate_id)
        .fetch_one(&pool)
        .await
        .expect("state");
    assert_eq!(cstate, "UNWINDING");

    // First unwind tick: refund fails with Timeout -> stays UNWINDING.
    unwind_failed_crates(&state).await.expect("unwind 1");
    let cstate_mid: String = sqlx::query_scalar("SELECT state FROM crates WHERE id = $1")
        .bind(crate_id)
        .fetch_one(&pool)
        .await
        .expect("state");
    assert_eq!(cstate_mid, "UNWINDING");

    // Second unwind tick: refund succeeds -> transitions to FAILED, all keys AVAILABLE.
    let failed = unwind_failed_crates(&state).await.expect("unwind 2");
    assert!(failed.contains(&crate_id));

    let cstate_end: String = sqlx::query_scalar("SELECT state FROM crates WHERE id = $1")
        .bind(crate_id)
        .fetch_one(&pool)
        .await
        .expect("state");
    assert_eq!(cstate_end, "FAILED");

    let avail: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint FROM license_keys WHERE product_id = $1 AND state = 'AVAILABLE'",
    )
    .bind(product_id)
    .fetch_one(&pool)
    .await
    .expect("avail");
    assert_eq!(avail, 2);
}

#[tokio::test]
async fn restart_during_capturing_resumes_and_issues_keys_once() {
    let Some((pool, _guard)) = setup_pool().await else {
        return;
    };
    let psp = Arc::new(MockPsp::with_webhook_secret("whsec_saga"));
    let mut config = Config::from_env().expect("config");
    config.jwt_secret = "saga-jwt".into();
    config.key_encryption_secret = "saga-key".into();
    let state = AppState::with_psp(pool.clone(), config, psp.clone());

    let (crate_id, product_id, payment_ids) =
        seed_crate_fixture(&pool, 2, 2, 3600, &["AUTHORIZED", "AUTHORIZED"]).await;

    for pid in &payment_ids {
        let auth = psp
            .authorize(AuthorizeRequest {
                payment_method_token: "pm_tok_visa_4242".into(),
                amount: PspMoney::try_new(5000, "USD").expect("usd"),
                idempotency_key: format!("authorize:{pid}"),
                hold_ttl_seconds: None,
            })
            .await
            .expect("auth");
        sqlx::query("UPDATE payments SET psp_payment_id = $2 WHERE id = $1")
            .bind(pid)
            .bind(&auth.psp_payment_id)
            .execute(&pool)
            .await
            .expect("set psp id");
    }

    // Simulate crash/restart mid-CAPTURING: crate is CAPTURING, payment 0 already CAPTURED.
    let psp_id0: String = sqlx::query_scalar("SELECT psp_payment_id FROM payments WHERE id = $1")
        .bind(payment_ids[0])
        .fetch_one(&pool)
        .await
        .expect("psp id");
    psp.capture(CaptureRequest {
        psp_payment_id: psp_id0,
        amount: PspMoney::try_new(3000, "USD").expect("usd"),
        idempotency_key: format!("capture:{}", payment_ids[0]),
    })
    .await
    .expect("pre-capture");

    sqlx::query("UPDATE payments SET state = 'CAPTURED', captured_amount = 3000 WHERE id = $1")
        .bind(payment_ids[0])
        .execute(&pool)
        .await
        .expect("mark captured");
    sqlx::query("UPDATE crates SET state = 'CAPTURING' WHERE id = $1")
        .bind(crate_id)
        .execute(&pool)
        .await
        .expect("mark capturing");

    // Resume capture on restart.
    let settled = capture_locked_crates(&state).await.expect("resume capture");
    assert!(settled.contains(&crate_id));

    let issued_ledger: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint FROM inventory_ledger
         WHERE product_id = $1 AND reason = 'KEY_ISSUED'",
    )
    .bind(product_id)
    .fetch_one(&pool)
    .await
    .expect("ledger");
    assert_eq!(issued_ledger, 2);
}

#[tokio::test]
async fn late_authorization_after_crate_closed_is_voided() {
    let Some((pool, _guard)) = setup_pool().await else {
        return;
    };
    let psp = Arc::new(MockPsp::with_webhook_secret("whsec_saga"));
    let mut config = Config::from_env().expect("config");
    config.jwt_secret = "saga-jwt".into();
    config.key_encryption_secret = "saga-key".into();
    let state = AppState::with_psp(pool.clone(), config, psp.clone());

    let (crate_id, product_id, payment_ids) =
        seed_crate_fixture(&pool, 2, 2, -120, &["AUTHORIZED"]).await;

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

    sqlx::query("UPDATE crates SET state = 'EXPIRED' WHERE id = $1")
        .bind(crate_id)
        .execute(&pool)
        .await
        .expect("mark expired");

    let voided = void_late_authorizations(&state).await.expect("void late");
    assert!(voided >= 1);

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
