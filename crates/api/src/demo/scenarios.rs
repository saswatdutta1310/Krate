use axum::extract::{Path, State};
use axum::Json;
use domain::Money;
use psp::{AuthorizeRequest, PspError};
use serde::Serialize;
use serde_json::{json, Value};
use sqlx::Row;
use uuid::Uuid;

use crate::audit::record_audit_event_scoped;
use crate::auth::AuthUser;
use crate::checkout::generate_crate_code;
use crate::crates::seats::claim_seat_tx;
use crate::crates::worker::run_deadline_and_capture_tick;
use crate::error::ApiError;
use crate::inventory::reservation::release_reserved_key;
use crate::realtime::notify_crate_updated;
use crate::state::AppState;

use super::require_demo_scope;

#[derive(Debug, Serialize)]
pub struct DemoScenarioResponseDto {
    pub demo_id: Uuid,
    pub scenario: String,
    pub detail: Value,
}

async fn load_demo_seeded_crate(state: &AppState, demo_id: Uuid) -> Result<(Uuid, Uuid), ApiError> {
    let row = sqlx::query(
        "SELECT c.id AS crate_id, c.product_id
         FROM demo_sessions ds
         JOIN crates c ON c.demo_id = ds.id AND c.code = ds.seeded_crate_code
         WHERE ds.id = $1",
    )
    .bind(demo_id)
    .fetch_optional(&state.pool)
    .await
    .map_err(|_| ApiError::internal("failed to load demo crate"))?;

    let Some(row) = row else {
        return Err(ApiError::not_found(
            "DEMO_CRATE_NOT_FOUND",
            "Seeded demo crate not found.",
        ));
    };

    let crate_id: Uuid = row
        .try_get("crate_id")
        .map_err(|_| ApiError::internal("invalid demo crate row"))?;
    let product_id: Uuid = row
        .try_get("product_id")
        .map_err(|_| ApiError::internal("invalid demo crate row"))?;
    Ok((crate_id, product_id))
}

pub async fn run_demo_scenario(
    State(state): State<AppState>,
    auth_user: AuthUser,
    Path((demo_id, scenario)): Path<(Uuid, String)>,
) -> Result<Json<DemoScenarioResponseDto>, ApiError> {
    require_demo_scope(&auth_user, demo_id)?;
    let scenario_name = scenario.trim().to_ascii_lowercase();

    let detail = match scenario_name.as_str() {
        "card_decline" => run_card_decline(&state, demo_id, auth_user.id).await?,
        "last_seat_race" => run_last_seat_race(&state, demo_id).await?,
        "duplicate_webhook" => run_duplicate_webhook(&state, demo_id).await?,
        "capture_timeout" => run_capture_timeout(&state, demo_id, auth_user.id).await?,
        "force_deadline" => run_force_deadline(&state, demo_id, auth_user.id).await?,
        _ => {
            return Err(ApiError::unprocessable(
                "INVALID_SCENARIO",
                "Scenario must be one of: card_decline, last_seat_race, duplicate_webhook, capture_timeout, force_deadline.",
                vec![],
            ));
        }
    };

    Ok(Json(DemoScenarioResponseDto {
        demo_id,
        scenario: scenario_name,
        detail,
    }))
}

async fn run_card_decline(
    state: &AppState,
    demo_id: Uuid,
    actor_id: Uuid,
) -> Result<Value, ApiError> {
    let (crate_id, _) = load_demo_seeded_crate(state, demo_id).await?;

    let mut tx1 = state
        .pool
        .begin()
        .await
        .map_err(|_| ApiError::internal("failed to begin card_decline tx"))?;
    let claimed = claim_seat_tx(&mut tx1, crate_id, actor_id, Some(demo_id)).await?;
    tx1.commit()
        .await
        .map_err(|_| ApiError::internal("failed to commit card_decline claim"))?;

    let money = Money::try_new(claimed.authorized_amount, &claimed.currency)
        .map_err(|e| ApiError::internal(format!("invalid money: {e}")))?;
    let auth_res = state
        .psp
        .authorize(AuthorizeRequest {
            payment_method_token: "pm_decline_demo".to_string(),
            amount: money,
            idempotency_key: claimed.outbound_idempotency_key.clone(),
            hold_ttl_seconds: None,
        })
        .await;

    let declined = matches!(auth_res, Err(PspError::Declined(_)));

    let mut tx2 = state
        .pool
        .begin()
        .await
        .map_err(|_| ApiError::internal("failed to begin card_decline cleanup tx"))?;
    sqlx::query(
        "UPDATE payments SET state = 'FAILED', updated_at = clock_timestamp() WHERE id = $1",
    )
    .bind(claimed.payment_id)
    .execute(&mut *tx2)
    .await
    .map_err(|_| ApiError::internal("failed to mark demo payment failed"))?;
    release_reserved_key(
        &mut tx2,
        claimed.seat_id,
        &format!("demo-decline:{}", claimed.payment_id),
    )
    .await?;
    sqlx::query(
        "UPDATE crate_seats
         SET status = 'DROPPED', license_key_id = NULL, left_at = clock_timestamp()
         WHERE id = $1",
    )
    .bind(claimed.seat_id)
    .execute(&mut *tx2)
    .await
    .map_err(|_| ApiError::internal("failed to drop declined demo seat"))?;
    sqlx::query("UPDATE crates SET version = version + 1 WHERE id = $1")
        .bind(crate_id)
        .execute(&mut *tx2)
        .await
        .map_err(|_| ApiError::internal("failed to bump demo crate version"))?;
    record_audit_event_scoped(
        &mut tx2,
        Some(demo_id),
        Some(actor_id),
        "crate",
        &crate_id.to_string(),
        "demo.scenario.card_decline",
        json!({ "payment_id": claimed.payment_id, "declined": declined }),
    )
    .await?;
    notify_crate_updated(&mut tx2, crate_id).await?;
    tx2.commit()
        .await
        .map_err(|_| ApiError::internal("failed to commit card_decline cleanup"))?;

    Ok(json!({
        "crate_id": crate_id,
        "payment_id": claimed.payment_id,
        "payment_state": "FAILED",
        "key_released": true,
        "declined": declined,
    }))
}

async fn run_last_seat_race(state: &AppState, demo_id: Uuid) -> Result<Value, ApiError> {
    let (_, product_id) = load_demo_seeded_crate(state, demo_id).await?;
    let users: Vec<Uuid> =
        sqlx::query_scalar("SELECT id FROM users WHERE demo_id = $1 ORDER BY email ASC LIMIT 3")
            .bind(demo_id)
            .fetch_all(&state.pool)
            .await
            .map_err(|_| ApiError::internal("failed to load demo personas"))?;
    if users.len() < 3 {
        return Err(ApiError::internal("missing demo personas"));
    }

    let pv_id: Uuid =
        sqlx::query_scalar("SELECT active_price_version_id FROM products WHERE id = $1")
            .bind(product_id)
            .fetch_one(&state.pool)
            .await
            .map_err(|_| ApiError::internal("failed to load demo pv"))?;

    let race_crate_id = Uuid::new_v4();
    let code = generate_crate_code();
    sqlx::query(
        "INSERT INTO crates (
            id, demo_id, code, product_id, price_version_id, host_id,
            min_seats, max_seats, state, version, expires_at
         )
         VALUES (
            $1, $2, $3, $4, $5, $6,
            1, 2, 'OPEN', 1, clock_timestamp() + INTERVAL '1 hour'
         )",
    )
    .bind(race_crate_id)
    .bind(demo_id)
    .bind(&code)
    .bind(product_id)
    .bind(pv_id)
    .bind(users[2])
    .execute(&state.pool)
    .await
    .map_err(|_| ApiError::internal("failed to create race crate"))?;

    let mut tx0 = state
        .pool
        .begin()
        .await
        .map_err(|_| ApiError::internal("failed to begin race seed tx"))?;
    claim_seat_tx(&mut tx0, race_crate_id, users[0], Some(demo_id)).await?;
    tx0.commit()
        .await
        .map_err(|_| ApiError::internal("failed to commit first race seat"))?;

    let claim_one = |uid: Uuid| {
        let pool = state.pool.clone();
        async move {
            let mut tx = pool
                .begin()
                .await
                .map_err(|_| ApiError::internal("tx begin"))?;
            let res = claim_seat_tx(&mut tx, race_crate_id, uid, Some(demo_id)).await;
            if res.is_ok() {
                tx.commit()
                    .await
                    .map_err(|_| ApiError::internal("commit"))?;
            }
            res
        }
    };

    let (r1, r2) = tokio::join!(claim_one(users[1]), claim_one(users[2]));
    let winners = usize::from(r1.is_ok()) + usize::from(r2.is_ok());
    let conflicts = usize::from(r1.is_err()) + usize::from(r2.is_err());

    Ok(json!({
        "crate_id": race_crate_id,
        "winners": winners,
        "conflicts": conflicts,
    }))
}

async fn run_duplicate_webhook(state: &AppState, demo_id: Uuid) -> Result<Value, ApiError> {
    let psp_event_id = format!("evt_demo_{}", Uuid::new_v4().simple());
    let payload = json!({
        "psp_event_id": psp_event_id,
        "demo_id": demo_id,
        "event_type": "payment.captured"
    });

    let first = sqlx::query(
        "INSERT INTO webhook_events (id, psp_event_id, event_type, payload, processed_at)
         VALUES ($1, $2, 'payment.captured', $3, clock_timestamp())
         ON CONFLICT (psp_event_id) DO NOTHING",
    )
    .bind(Uuid::new_v4())
    .bind(&psp_event_id)
    .bind(&payload)
    .execute(&state.pool)
    .await
    .map_err(|_| ApiError::internal("failed to insert first webhook"))?;

    let second = sqlx::query(
        "INSERT INTO webhook_events (id, psp_event_id, event_type, payload, processed_at)
         VALUES ($1, $2, 'payment.captured', $3, clock_timestamp())
         ON CONFLICT (psp_event_id) DO NOTHING",
    )
    .bind(Uuid::new_v4())
    .bind(&psp_event_id)
    .bind(&payload)
    .execute(&state.pool)
    .await
    .map_err(|_| ApiError::internal("failed to insert duplicate webhook"))?;

    Ok(json!({
        "psp_event_id": psp_event_id,
        "first_deduplicated": first.rows_affected() == 0,
        "second_deduplicated": second.rows_affected() == 0,
    }))
}

async fn run_capture_timeout(
    state: &AppState,
    demo_id: Uuid,
    actor_id: Uuid,
) -> Result<Value, ApiError> {
    let (crate_id, _) = load_demo_seeded_crate(state, demo_id).await?;

    let mut tx = state
        .pool
        .begin()
        .await
        .map_err(|_| ApiError::internal("failed to begin capture_timeout tx"))?;
    let claimed = claim_seat_tx(&mut tx, crate_id, actor_id, Some(demo_id)).await?;
    sqlx::query(
        "UPDATE payments SET state = 'UNKNOWN', updated_at = clock_timestamp() WHERE id = $1",
    )
    .bind(claimed.payment_id)
    .execute(&mut *tx)
    .await
    .map_err(|_| ApiError::internal("failed to mark demo payment unknown"))?;
    record_audit_event_scoped(
        &mut tx,
        Some(demo_id),
        Some(actor_id),
        "crate",
        &crate_id.to_string(),
        "demo.scenario.capture_timeout",
        json!({ "payment_id": claimed.payment_id, "payment_state": "UNKNOWN" }),
    )
    .await?;
    notify_crate_updated(&mut tx, crate_id).await?;
    tx.commit()
        .await
        .map_err(|_| ApiError::internal("failed to commit capture_timeout"))?;

    Ok(json!({
        "crate_id": crate_id,
        "payment_id": claimed.payment_id,
        "payment_state": "UNKNOWN",
    }))
}

async fn run_force_deadline(
    state: &AppState,
    demo_id: Uuid,
    actor_id: Uuid,
) -> Result<Value, ApiError> {
    let (crate_id, _) = load_demo_seeded_crate(state, demo_id).await?;

    let mut tx = state
        .pool
        .begin()
        .await
        .map_err(|_| ApiError::internal("failed to begin force_deadline tx"))?;
    sqlx::query(
        "UPDATE crates
         SET expires_at = GREATEST(created_at + INTERVAL '1 second', clock_timestamp() - INTERVAL '120 seconds')
         WHERE id = $1 AND demo_id = $2",
    )
    .bind(crate_id)
    .bind(demo_id)
    .execute(&mut *tx)
    .await
    .map_err(|_| ApiError::internal("failed to force demo crate deadline"))?;
    record_audit_event_scoped(
        &mut tx,
        Some(demo_id),
        Some(actor_id),
        "crate",
        &crate_id.to_string(),
        "demo.scenario.force_deadline",
        json!({ "crate_id": crate_id }),
    )
    .await?;
    tx.commit()
        .await
        .map_err(|_| ApiError::internal("failed to commit force_deadline"))?;

    run_deadline_and_capture_tick(state).await?;

    let new_state: String = sqlx::query_scalar("SELECT state FROM crates WHERE id = $1")
        .bind(crate_id)
        .fetch_one(&state.pool)
        .await
        .map_err(|_| ApiError::internal("failed to read demo crate state"))?;

    Ok(json!({
        "crate_id": crate_id,
        "state": new_state,
    }))
}
