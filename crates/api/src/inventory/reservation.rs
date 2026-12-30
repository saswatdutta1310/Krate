use sqlx::{PgConnection, PgPool, Row};
use uuid::Uuid;

use crate::error::ApiError;

pub async fn reserve_available_key(
    conn: &mut PgConnection,
    product_id: Uuid,
    seat_id: Uuid,
    reference_id: &str,
) -> Result<Uuid, ApiError> {
    reserve_available_key_scoped(conn, None, product_id, seat_id, reference_id).await
}

pub async fn reserve_available_key_scoped(
    conn: &mut PgConnection,
    demo_id: Option<Uuid>,
    product_id: Uuid,
    seat_id: Uuid,
    reference_id: &str,
) -> Result<Uuid, ApiError> {
    let key_id: Option<Uuid> = sqlx::query_scalar(
        "SELECT id
         FROM license_keys
         WHERE product_id = $1 AND state = 'AVAILABLE' AND demo_id IS NOT DISTINCT FROM $2
         ORDER BY id ASC
         LIMIT 1
         FOR UPDATE SKIP LOCKED",
    )
    .bind(product_id)
    .bind(demo_id)
    .fetch_optional(&mut *conn)
    .await
    .map_err(|_| ApiError::internal("failed to claim available license key"))?;

    let Some(key_id) = key_id else {
        return Err(ApiError::conflict(
            "OUT_OF_STOCK",
            "No available license keys for this product.",
        ));
    };

    sqlx::query(
        "UPDATE license_keys
         SET state = 'RESERVED', reserved_seat_id = $2
         WHERE id = $1",
    )
    .bind(key_id)
    .bind(seat_id)
    .execute(&mut *conn)
    .await
    .map_err(|_| ApiError::internal("failed to reserve license key"))?;

    sqlx::query(
        "INSERT INTO inventory_ledger (demo_id, product_id, license_key_id, delta, reason, reference_id)
         VALUES ($1, $2, $3, -1, 'SEAT_RESERVED', $4)",
    )
    .bind(demo_id)
    .bind(product_id)
    .bind(key_id)
    .bind(reference_id)
    .execute(&mut *conn)
    .await
    .map_err(|_| ApiError::internal("failed to record SEAT_RESERVED ledger entry"))?;

    Ok(key_id)
}

pub async fn release_reserved_key(
    conn: &mut PgConnection,
    seat_id: Uuid,
    reference_id: &str,
) -> Result<Option<Uuid>, ApiError> {
    let row = sqlx::query(
        "UPDATE license_keys
         SET state = 'AVAILABLE', reserved_seat_id = NULL
         WHERE reserved_seat_id = $1 AND state = 'RESERVED'
         RETURNING id, product_id, demo_id",
    )
    .bind(seat_id)
    .fetch_optional(&mut *conn)
    .await
    .map_err(|_| ApiError::internal("failed to release reserved key"))?;

    let Some(row) = row else {
        return Ok(None);
    };
    let key_id: Uuid = row
        .try_get("id")
        .map_err(|_| ApiError::internal("invalid key row"))?;
    let product_id: Uuid = row
        .try_get("product_id")
        .map_err(|_| ApiError::internal("invalid key row"))?;
    let demo_id: Option<Uuid> = row
        .try_get("demo_id")
        .map_err(|_| ApiError::internal("invalid key row"))?;

    sqlx::query(
        "INSERT INTO inventory_ledger (demo_id, product_id, license_key_id, delta, reason, reference_id)
         VALUES ($1, $2, $3, 1, 'SEAT_RELEASED', $4)",
    )
    .bind(demo_id)
    .bind(product_id)
    .bind(key_id)
    .bind(reference_id)
    .execute(&mut *conn)
    .await
    .map_err(|_| ApiError::internal("failed to record SEAT_RELEASED ledger entry"))?;

    Ok(Some(key_id))
}

pub async fn issue_reserved_key(
    conn: &mut PgConnection,
    seat_id: Uuid,
    reference_id: &str,
) -> Result<Option<Uuid>, ApiError> {
    let row = sqlx::query(
        "UPDATE license_keys
         SET state = 'ISSUED', issued_at = clock_timestamp()
         WHERE reserved_seat_id = $1 AND state = 'RESERVED'
         RETURNING id, product_id, demo_id",
    )
    .bind(seat_id)
    .fetch_optional(&mut *conn)
    .await
    .map_err(|_| ApiError::internal("failed to issue reserved key"))?;

    let Some(row) = row else {
        return Ok(None);
    };
    let key_id: Uuid = row
        .try_get("id")
        .map_err(|_| ApiError::internal("invalid key row"))?;
    let product_id: Uuid = row
        .try_get("product_id")
        .map_err(|_| ApiError::internal("invalid key row"))?;
    let demo_id: Option<Uuid> = row
        .try_get("demo_id")
        .map_err(|_| ApiError::internal("invalid key row"))?;

    sqlx::query(
        "INSERT INTO inventory_ledger (demo_id, product_id, license_key_id, delta, reason, reference_id)
         VALUES ($1, $2, $3, -1, 'KEY_ISSUED', $4)",
    )
    .bind(demo_id)
    .bind(product_id)
    .bind(key_id)
    .bind(reference_id)
    .execute(&mut *conn)
    .await
    .map_err(|_| ApiError::internal("failed to record KEY_ISSUED ledger entry"))?;

    Ok(Some(key_id))
}

pub async fn expire_stale_reservations(pool: &PgPool, ttl_seconds: i64) -> Result<u64, ApiError> {
    let mut tx = pool
        .begin()
        .await
        .map_err(|_| ApiError::internal("failed to begin expiry tx"))?;

    let stale_rows = sqlx::query(
        "SELECT lk.id AS key_id, lk.product_id, lk.reserved_seat_id AS seat_id,
                cs.crate_id, p.id AS payment_id, p.state AS payment_state
         FROM license_keys lk
         JOIN crate_seats cs ON cs.id = lk.reserved_seat_id
         LEFT JOIN orders o ON o.seat_id = cs.id
         LEFT JOIN payments p ON p.order_id = o.id
         WHERE lk.state = 'RESERVED'
           AND cs.joined_at <= clock_timestamp() - ($1 * INTERVAL '1 second')
           AND (p.id IS NULL OR p.state IN ('AUTHORIZING', 'FAILED', 'VOIDED'))
         FOR UPDATE OF lk SKIP LOCKED",
    )
    .bind(ttl_seconds)
    .fetch_all(&mut *tx)
    .await
    .map_err(|_| ApiError::internal("failed to query stale reservations"))?;

    let mut released = 0u64;
    for row in stale_rows {
        let key_id: Uuid = row
            .try_get("key_id")
            .map_err(|_| ApiError::internal("invalid stale row"))?;
        let product_id: Uuid = row
            .try_get("product_id")
            .map_err(|_| ApiError::internal("invalid stale row"))?;
        let seat_id: Uuid = row
            .try_get("seat_id")
            .map_err(|_| ApiError::internal("invalid stale row"))?;
        let crate_id: Uuid = row
            .try_get("crate_id")
            .map_err(|_| ApiError::internal("invalid stale row"))?;
        let payment_id: Option<Uuid> = row
            .try_get("payment_id")
            .map_err(|_| ApiError::internal("invalid stale row"))?;
        let payment_state: Option<String> = row
            .try_get("payment_state")
            .map_err(|_| ApiError::internal("invalid stale row"))?;

        sqlx::query(
            "UPDATE license_keys
             SET state = 'AVAILABLE', reserved_seat_id = NULL
             WHERE id = $1",
        )
        .bind(key_id)
        .execute(&mut *tx)
        .await
        .map_err(|_| ApiError::internal("failed to release stale key"))?;

        sqlx::query(
            "UPDATE crate_seats
             SET status = 'DROPPED', license_key_id = NULL, left_at = clock_timestamp()
             WHERE id = $1 AND status = 'ACTIVE'",
        )
        .bind(seat_id)
        .execute(&mut *tx)
        .await
        .map_err(|_| ApiError::internal("failed to drop stale seat"))?;

        if let (Some(pid), Some("AUTHORIZING")) = (payment_id, payment_state.as_deref()) {
            sqlx::query(
                "UPDATE payments SET state = 'FAILED', updated_at = clock_timestamp() WHERE id = $1",
            )
            .bind(pid)
            .execute(&mut *tx)
            .await
            .map_err(|_| ApiError::internal("failed to mark abandoned payment failed"))?;
        }

        sqlx::query("UPDATE crates SET version = version + 1 WHERE id = $1")
            .bind(crate_id)
            .execute(&mut *tx)
            .await
            .map_err(|_| ApiError::internal("failed to bump crate version"))?;

        sqlx::query(
            "INSERT INTO inventory_ledger (demo_id, product_id, license_key_id, delta, reason, reference_id)
             VALUES (NULL, $1, $2, 1, 'SEAT_RELEASED', $3)",
        )
        .bind(product_id)
        .bind(key_id)
        .bind(format!("expire:{seat_id}"))
        .execute(&mut *tx)
        .await
        .map_err(|_| ApiError::internal("failed to record expiry ledger entry"))?;

        released += 1;
    }

    tx.commit()
        .await
        .map_err(|_| ApiError::internal("failed to commit reservation expiry"))?;

    Ok(released)
}
