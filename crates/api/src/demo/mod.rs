pub mod scenarios;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::{Deserialize, Serialize};
use sqlx::{PgConnection, PgPool, Row};
use uuid::Uuid;

use crate::audit::record_audit_event_scoped;
use crate::auth::tokens::issue_scoped_access_token;
use crate::auth::AuthUser;
use crate::checkout::generate_crate_code;
use crate::error::ApiError;
use crate::inventory::crypto::encrypt_license_key;
use crate::realtime::notify_crate_updated;
use crate::state::AppState;

const DEMO_TTL_SECONDS: i64 = 7200;

#[derive(Debug, Clone, Serialize)]
pub struct DemoPersonaDto {
    pub role: String,
    pub user_id: Uuid,
    pub email: String,
    pub display_name: String,
    pub access_token: String,
}

#[derive(Debug, Serialize)]
pub struct DemoSessionResponseDto {
    pub demo_id: Uuid,
    pub seeded_crate_code: String,
    pub crate_id: Uuid,
    pub product_id: Uuid,
    pub expires_at: String,
    pub active_persona: String,
    pub personas: Vec<DemoPersonaDto>,
}

struct DemoProductSpec<'a> {
    slug: &'a str,
    name: &'a str,
    summary: &'a str,
    category: &'a str,
    tiers: &'a [(i32, i64)],
    key_prefix: &'a str,
    key_count: usize,
}

async fn seed_demo_product(
    conn: &mut PgConnection,
    demo_id: Uuid,
    vendor_id: Uuid,
    spec: DemoProductSpec<'_>,
    key_secret: &str,
) -> Result<Uuid, ApiError> {
    let product_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO products (
            id, demo_id, vendor_id, slug, name, summary, description, category, state, version
         )
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, 'draft', 1)",
    )
    .bind(product_id)
    .bind(demo_id)
    .bind(vendor_id)
    .bind(spec.slug)
    .bind(spec.name)
    .bind(spec.summary)
    .bind(format!(
        "{} Scoped to demo session {demo_id}.",
        spec.summary
    ))
    .bind(spec.category)
    .execute(&mut *conn)
    .await
    .map_err(|_| ApiError::internal("failed to seed demo product"))?;

    let pv_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO price_versions (id, product_id, version, state, published_at)
         VALUES ($1, $2, 1, 'draft', NULL)",
    )
    .bind(pv_id)
    .bind(product_id)
    .execute(&mut *conn)
    .await
    .map_err(|_| ApiError::internal("failed to seed demo price version"))?;

    for &(min_qty, amount) in spec.tiers {
        sqlx::query(
            "INSERT INTO price_tiers (id, price_version_id, min_qty, unit_price_amount, currency)
             VALUES ($1, $2, $3, $4, 'USD')",
        )
        .bind(Uuid::new_v4())
        .bind(pv_id)
        .bind(min_qty)
        .bind(amount)
        .execute(&mut *conn)
        .await
        .map_err(|_| ApiError::internal("failed to seed demo price tier"))?;
    }

    sqlx::query(
        "UPDATE price_versions
         SET state = 'published', published_at = clock_timestamp()
         WHERE id = $1",
    )
    .bind(pv_id)
    .execute(&mut *conn)
    .await
    .map_err(|_| ApiError::internal("failed to publish demo price version"))?;

    sqlx::query(
        "UPDATE products
         SET state = 'published', active_price_version_id = $1
         WHERE id = $2",
    )
    .bind(pv_id)
    .bind(product_id)
    .execute(&mut *conn)
    .await
    .map_err(|_| ApiError::internal("failed to publish demo product"))?;

    for i in 1..=spec.key_count {
        let key_id = Uuid::new_v4();
        let raw_key = format!("{}-{i:03}", spec.key_prefix);
        let encrypted = encrypt_license_key(product_id, key_secret, &raw_key)?;
        sqlx::query(
            "INSERT INTO license_keys (id, demo_id, product_id, key_value, state)
             VALUES ($1, $2, $3, $4, 'AVAILABLE')",
        )
        .bind(key_id)
        .bind(demo_id)
        .bind(product_id)
        .bind(encrypted)
        .execute(&mut *conn)
        .await
        .map_err(|_| ApiError::internal("failed to seed demo license key"))?;

        sqlx::query(
            "INSERT INTO inventory_ledger (demo_id, product_id, license_key_id, delta, reason, reference_id)
             VALUES ($1, $2, $3, 1, 'VENDOR_UPLOAD', 'demo-seed')",
        )
        .bind(demo_id)
        .bind(product_id)
        .bind(key_id)
        .execute(&mut *conn)
        .await
        .map_err(|_| ApiError::internal("failed to record demo inventory ledger"))?;
    }

    Ok(product_id)
}

pub async fn create_demo_session(State(state): State<AppState>) -> Result<Response, ApiError> {
    let demo_id = Uuid::new_v4();
    let code = generate_crate_code();

    let mut tx = state
        .pool
        .begin()
        .await
        .map_err(|_| ApiError::internal("failed to begin demo session tx"))?;

    let expires_at: String = sqlx::query_scalar(
        "INSERT INTO demo_sessions (id, seeded_crate_code, expires_at)
         VALUES ($1, $2, clock_timestamp() + INTERVAL '2 hours')
         RETURNING to_char(expires_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"')",
    )
    .bind(demo_id)
    .bind(&code)
    .fetch_one(&mut *tx)
    .await
    .map_err(|_| ApiError::internal("failed to create demo session"))?;

    let persona_specs = [
        ("host", "demo-host@stackcrate.demo", "Forge Host (Demo)"),
        ("buyer_1", "demo-buyer-1@stackcrate.demo", "Alex (Buyer 1)"),
        ("buyer_2", "demo-buyer-2@stackcrate.demo", "Sam (Buyer 2)"),
    ];

    let mut personas = Vec::with_capacity(persona_specs.len());
    for (role, email, display_name) in persona_specs {
        let user_id = Uuid::new_v4();
        sqlx::query(
            "INSERT INTO users (id, demo_id, email, password_hash, display_name)
             VALUES ($1, $2, $3, 'demo-no-password', $4)",
        )
        .bind(user_id)
        .bind(demo_id)
        .bind(email)
        .bind(display_name)
        .execute(&mut *tx)
        .await
        .map_err(|_| ApiError::internal("failed to seed demo persona"))?;

        let token = issue_scoped_access_token(
            user_id,
            email,
            Some(demo_id),
            &state.config.jwt_secret,
            DEMO_TTL_SECONDS,
        )?;

        personas.push(DemoPersonaDto {
            role: role.to_string(),
            user_id,
            email: email.to_string(),
            display_name: display_name.to_string(),
            access_token: token,
        });
    }

    let host_id = personas[0].user_id;
    let vendor_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO vendors (id, demo_id, owner_user_id, slug, name)
         VALUES ($1, $2, $3, 'forgeworks-demo', 'ForgeWorks Demo')",
    )
    .bind(vendor_id)
    .bind(demo_id)
    .bind(host_id)
    .execute(&mut *tx)
    .await
    .map_err(|_| ApiError::internal("failed to seed demo vendor"))?;

    let primary_product_id = seed_demo_product(
        &mut tx,
        demo_id,
        vendor_id,
        DemoProductSpec {
            slug: "forge-profiler-pro",
            name: "Forge Profiler Pro",
            summary: "Low-overhead sampling profiler for Rust and Go binaries.",
            category: "cli-tools",
            tiers: &[(1, 4900), (2, 3900), (4, 2900)],
            key_prefix: "FORGE-DEMO",
            key_count: 6,
        },
        &state.config.key_encryption_secret,
    )
    .await?;

    let _secondary_product_id = seed_demo_product(
        &mut tx,
        demo_id,
        vendor_id,
        DemoProductSpec {
            slug: "tracegrid-studio",
            name: "TraceGrid Studio",
            summary: "Distributed trace viewer for local development.",
            category: "observability",
            tiers: &[(1, 3500), (3, 2500)],
            key_prefix: "TRACE-DEMO",
            key_count: 4,
        },
        &state.config.key_encryption_secret,
    )
    .await?;

    let pv_id: Uuid =
        sqlx::query_scalar("SELECT active_price_version_id FROM products WHERE id = $1")
            .bind(primary_product_id)
            .fetch_one(&mut *tx)
            .await
            .map_err(|_| ApiError::internal("failed to load demo product pv"))?;

    let crate_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO crates (
            id, demo_id, code, product_id, price_version_id, host_id,
            min_seats, max_seats, state, version, expires_at
         )
         VALUES (
            $1, $2, $3, $4, $5, $6,
            2, 4, 'OPEN', 1, clock_timestamp() + INTERVAL '2 hours'
         )",
    )
    .bind(crate_id)
    .bind(demo_id)
    .bind(&code)
    .bind(primary_product_id)
    .bind(pv_id)
    .bind(host_id)
    .execute(&mut *tx)
    .await
    .map_err(|_| ApiError::internal("failed to seed demo crate"))?;

    record_audit_event_scoped(
        &mut tx,
        Some(demo_id),
        Some(host_id),
        "crate",
        &crate_id.to_string(),
        "crate.created",
        serde_json::json!({ "state": "OPEN", "version": 1, "demo": true }),
    )
    .await?;

    notify_crate_updated(&mut tx, crate_id).await?;

    tx.commit()
        .await
        .map_err(|_| ApiError::internal("failed to commit demo session"))?;

    Ok((
        StatusCode::CREATED,
        Json(DemoSessionResponseDto {
            demo_id,
            seeded_crate_code: code,
            crate_id,
            product_id: primary_product_id,
            expires_at,
            active_persona: "host".to_string(),
            personas,
        }),
    )
        .into_response())
}

#[derive(Debug, Deserialize)]
pub struct SwitchPersonaRequest {
    pub persona: String,
}

pub(crate) fn require_demo_scope(auth_user: &AuthUser, demo_id: Uuid) -> Result<(), ApiError> {
    if auth_user.demo_id != Some(demo_id) {
        return Err(ApiError::forbidden(
            "DEMO_SCOPE_FORBIDDEN",
            "Token is not authorized for this demo session.",
        ));
    }
    Ok(())
}

pub async fn switch_demo_persona(
    State(state): State<AppState>,
    auth_user: AuthUser,
    Path(demo_id): Path<Uuid>,
    Json(req): Json<SwitchPersonaRequest>,
) -> Result<Json<DemoPersonaDto>, ApiError> {
    require_demo_scope(&auth_user, demo_id)?;

    let role = req.persona.trim().to_ascii_lowercase();
    let email = match role.as_str() {
        "host" => "demo-host@stackcrate.demo",
        "buyer_1" => "demo-buyer-1@stackcrate.demo",
        "buyer_2" => "demo-buyer-2@stackcrate.demo",
        _ => {
            return Err(ApiError::unprocessable(
                "INVALID_PERSONA",
                "Persona must be one of: host, buyer_1, buyer_2.",
                vec![],
            ));
        }
    };

    let row = sqlx::query(
        "SELECT id, email, display_name
         FROM users
         WHERE demo_id = $1 AND email = $2",
    )
    .bind(demo_id)
    .bind(email)
    .fetch_optional(&state.pool)
    .await
    .map_err(|_| ApiError::internal("failed to load demo persona"))?;

    let Some(row) = row else {
        return Err(ApiError::not_found(
            "DEMO_NOT_FOUND",
            "Demo session or persona not found.",
        ));
    };

    let user_id: Uuid = row
        .try_get("id")
        .map_err(|_| ApiError::internal("invalid demo user row"))?;
    let email_str: String = row
        .try_get("email")
        .map_err(|_| ApiError::internal("invalid demo user row"))?;
    let display_name: String = row
        .try_get("display_name")
        .map_err(|_| ApiError::internal("invalid demo user row"))?;

    let access_token = issue_scoped_access_token(
        user_id,
        &email_str,
        Some(demo_id),
        &state.config.jwt_secret,
        DEMO_TTL_SECONDS,
    )?;

    Ok(Json(DemoPersonaDto {
        role,
        user_id,
        email: email_str,
        display_name,
        access_token,
    }))
}

pub async fn cleanup_expired_demo_sessions(pool: &PgPool) -> Result<u64, ApiError> {
    let expired_ids: Vec<Uuid> = sqlx::query_scalar(
        "SELECT id FROM demo_sessions WHERE expires_at <= clock_timestamp() LIMIT 50",
    )
    .fetch_all(pool)
    .await
    .map_err(|_| ApiError::internal("failed to query expired demo sessions"))?;

    if expired_ids.is_empty() {
        return Ok(0);
    }

    let mut tx = pool
        .begin()
        .await
        .map_err(|_| ApiError::internal("failed to begin demo cleanup tx"))?;

    let mut deleted = 0u64;
    for demo_id in expired_ids {
        sqlx::query("DELETE FROM payments WHERE demo_id = $1")
            .bind(demo_id)
            .execute(&mut *tx)
            .await
            .map_err(|_| ApiError::internal("failed to delete demo payments"))?;
        sqlx::query("DELETE FROM orders WHERE demo_id = $1")
            .bind(demo_id)
            .execute(&mut *tx)
            .await
            .map_err(|_| ApiError::internal("failed to delete demo orders"))?;
        sqlx::query("DELETE FROM inventory_ledger WHERE demo_id = $1")
            .bind(demo_id)
            .execute(&mut *tx)
            .await
            .map_err(|_| ApiError::internal("failed to delete demo ledger"))?;
        sqlx::query("UPDATE crate_seats SET license_key_id = NULL WHERE demo_id = $1")
            .bind(demo_id)
            .execute(&mut *tx)
            .await
            .map_err(|_| ApiError::internal("failed to unlink demo seat keys"))?;
        sqlx::query("UPDATE license_keys SET reserved_seat_id = NULL WHERE demo_id = $1")
            .bind(demo_id)
            .execute(&mut *tx)
            .await
            .map_err(|_| ApiError::internal("failed to unlink demo key seats"))?;
        sqlx::query("DELETE FROM crate_seats WHERE demo_id = $1")
            .bind(demo_id)
            .execute(&mut *tx)
            .await
            .map_err(|_| ApiError::internal("failed to delete demo seats"))?;
        sqlx::query("DELETE FROM license_keys WHERE demo_id = $1")
            .bind(demo_id)
            .execute(&mut *tx)
            .await
            .map_err(|_| ApiError::internal("failed to delete demo keys"))?;
        sqlx::query("DELETE FROM crates WHERE demo_id = $1")
            .bind(demo_id)
            .execute(&mut *tx)
            .await
            .map_err(|_| ApiError::internal("failed to delete demo crates"))?;
        sqlx::query("UPDATE products SET active_price_version_id = NULL WHERE demo_id = $1")
            .bind(demo_id)
            .execute(&mut *tx)
            .await
            .map_err(|_| ApiError::internal("failed to clear demo product pv"))?;
        sqlx::query(
            "DELETE FROM price_versions pv
             USING products p
             WHERE pv.product_id = p.id AND p.demo_id = $1",
        )
        .bind(demo_id)
        .execute(&mut *tx)
        .await
        .map_err(|_| ApiError::internal("failed to delete demo price versions"))?;
        sqlx::query("DELETE FROM products WHERE demo_id = $1")
            .bind(demo_id)
            .execute(&mut *tx)
            .await
            .map_err(|_| ApiError::internal("failed to delete demo products"))?;
        sqlx::query("DELETE FROM vendors WHERE demo_id = $1")
            .bind(demo_id)
            .execute(&mut *tx)
            .await
            .map_err(|_| ApiError::internal("failed to delete demo vendors"))?;
        sqlx::query("DELETE FROM audit_events WHERE demo_id = $1")
            .bind(demo_id)
            .execute(&mut *tx)
            .await
            .map_err(|_| ApiError::internal("failed to delete demo audit events"))?;
        sqlx::query("DELETE FROM outbox WHERE demo_id = $1")
            .bind(demo_id)
            .execute(&mut *tx)
            .await
            .map_err(|_| ApiError::internal("failed to delete demo outbox"))?;
        sqlx::query("DELETE FROM users WHERE demo_id = $1")
            .bind(demo_id)
            .execute(&mut *tx)
            .await
            .map_err(|_| ApiError::internal("failed to delete demo users"))?;
        let res = sqlx::query("DELETE FROM demo_sessions WHERE id = $1")
            .bind(demo_id)
            .execute(&mut *tx)
            .await
            .map_err(|_| ApiError::internal("failed to delete demo session"))?;
        deleted += res.rows_affected();
    }

    tx.commit()
        .await
        .map_err(|_| ApiError::internal("failed to commit demo cleanup tx"))?;
    Ok(deleted)
}
