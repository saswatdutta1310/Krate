use domain::crate_sm::IN_FLIGHT_GRACE_SECONDS;
use domain::{CrateEvent, CrateState};
use sqlx::{PgPool, Row};
use uuid::Uuid;

use crate::error::ApiError;

pub async fn lock_filled_and_due_crates(pool: &PgPool) -> Result<Vec<Uuid>, ApiError> {
    let grace_secs = i64::try_from(IN_FLIGHT_GRACE_SECONDS).unwrap_or(60);

    let candidate_ids: Vec<Uuid> = sqlx::query_scalar(
        "SELECT c.id
         FROM crates c
         WHERE c.demo_id IS NULL
           AND c.state = 'OPEN'
           AND (
               (
                   SELECT COUNT(*)::bigint
                   FROM crate_seats cs
                   JOIN orders o ON o.seat_id = cs.id
                   JOIN payments p ON p.order_id = o.id
                   WHERE cs.crate_id = c.id
                     AND cs.status = 'ACTIVE'
                     AND p.state = 'AUTHORIZED'
               ) >= c.max_seats
               OR c.expires_at <= clock_timestamp()
           )
         ORDER BY c.expires_at ASC, c.id ASC
         LIMIT 50",
    )
    .fetch_all(pool)
    .await
    .map_err(|_| ApiError::internal("failed to query filled/due crates"))?;

    let mut locked_ids = Vec::new();

    for crate_id in candidate_ids {
        let mut tx = pool
            .begin()
            .await
            .map_err(|_| ApiError::internal("failed to begin lock crate tx"))?;

        let row = sqlx::query(
            "SELECT state, min_seats, max_seats,
                    expires_at <= clock_timestamp() AS is_due,
                    expires_at + ($2 * INTERVAL '1 second') <= clock_timestamp() AS past_grace
             FROM crates
             WHERE id = $1 AND demo_id IS NULL AND state = 'OPEN'
             FOR UPDATE SKIP LOCKED",
        )
        .bind(crate_id)
        .bind(grace_secs)
        .fetch_optional(&mut *tx)
        .await
        .map_err(|_| ApiError::internal("failed to lock candidate crate"))?;

        let Some(row) = row else {
            tx.commit()
                .await
                .map_err(|_| ApiError::internal("failed to commit skipped lock tx"))?;
            continue;
        };

        let min_seats: i32 = row
            .try_get("min_seats")
            .map_err(|_| ApiError::internal("invalid crate row"))?;
        let max_seats: i32 = row
            .try_get("max_seats")
            .map_err(|_| ApiError::internal("invalid crate row"))?;
        let is_due: bool = row
            .try_get("is_due")
            .map_err(|_| ApiError::internal("invalid crate row"))?;
        let past_grace: bool = row
            .try_get("past_grace")
            .map_err(|_| ApiError::internal("invalid crate row"))?;

        let authorized_seats: i64 = sqlx::query_scalar(
            "SELECT COUNT(*)::bigint
             FROM crate_seats cs
             JOIN orders o ON o.seat_id = cs.id
             JOIN payments p ON p.order_id = o.id
             WHERE cs.crate_id = $1 AND cs.status = 'ACTIVE' AND p.state = 'AUTHORIZED'",
        )
        .bind(crate_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(|_| ApiError::internal("failed to count authorized seats"))?;

        let authorizing_seats: i64 = sqlx::query_scalar(
            "SELECT COUNT(*)::bigint
             FROM crate_seats cs
             JOIN orders o ON o.seat_id = cs.id
             JOIN payments p ON p.order_id = o.id
             WHERE cs.crate_id = $1 AND cs.status = 'ACTIVE' AND p.state = 'AUTHORIZING'",
        )
        .bind(crate_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(|_| ApiError::internal("failed to count authorizing seats"))?;

        let auth_u32 = u32::try_from(authorized_seats).unwrap_or(0);
        let min_u32 = u32::try_from(min_seats).unwrap_or(1);
        let max_u32 = u32::try_from(max_seats).unwrap_or(1);

        let next_state = if auth_u32 >= max_u32 {
            CrateState::Open
                .transition(CrateEvent::SeatAuthorized {
                    authorized_seats: auth_u32,
                    max_seats: max_u32,
                })
                .map_err(|e| ApiError::internal(format!("invalid crate transition: {e}")))?
        } else if is_due && (authorizing_seats == 0 || past_grace) {
            CrateState::Open
                .transition(CrateEvent::DeadlineReached {
                    authorized_seats: auth_u32,
                    min_seats: min_u32,
                })
                .map_err(|e| ApiError::internal(format!("invalid crate transition: {e}")))?
        } else {
            CrateState::Open
        };

        if next_state == CrateState::Locked {
            sqlx::query("UPDATE crates SET state = 'LOCKED', version = version + 1 WHERE id = $1")
                .bind(crate_id)
                .execute(&mut *tx)
                .await
                .map_err(|_| ApiError::internal("failed to lock crate"))?;
            locked_ids.push(crate_id);
        }

        tx.commit()
            .await
            .map_err(|_| ApiError::internal("failed to commit lock crate tx"))?;
    }

    Ok(locked_ids)
}
