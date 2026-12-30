use axum::extract::{Path, State};
use axum::Json;
use serde::Serialize;
use serde_json::{Map, Value};
use sqlx::{PgConnection, Row};
use uuid::Uuid;

use crate::auth::AuthUser;
use crate::crates::load_crate_detail;
use crate::error::ApiError;
use crate::state::AppState;

fn is_sensitive_key(key: &str) -> bool {
    let lower = key.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "key"
            | "key_value"
            | "license_key"
            | "token"
            | "access_token"
            | "refresh_token"
            | "payment_method_token"
            | "password"
            | "password_hash"
            | "secret"
            | "authorization"
            | "cookie"
    ) || lower.ends_with("_token")
        || lower.ends_with("_secret")
        || lower.ends_with("_key") && lower != "outbound_idempotency_key"
}

fn is_email_key(key: &str) -> bool {
    key.to_ascii_lowercase().contains("email")
}

fn looks_like_email(s: &str) -> bool {
    if let Some((local, domain)) = s.split_once('@') {
        !local.is_empty() && !local.contains(' ') && domain.contains('.') && !domain.contains(' ')
    } else {
        false
    }
}

fn redact_string(s: &str) -> String {
    if looks_like_email(s) {
        "[REDACTED_EMAIL]".to_string()
    } else if s.starts_with("enc:v1:")
        || s.starts_with("pm_")
        || s.starts_with("Bearer ")
        || s.starts_with("whsec_")
    {
        "[REDACTED]".to_string()
    } else {
        s.to_string()
    }
}

pub fn redact_json_value(value: Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut out = Map::with_capacity(map.len());
            for (k, v) in map {
                if is_email_key(&k) {
                    out.insert(k, Value::String("[REDACTED_EMAIL]".to_string()));
                } else if is_sensitive_key(&k) {
                    out.insert(k, Value::String("[REDACTED]".to_string()));
                } else {
                    out.insert(k, redact_json_value(v));
                }
            }
            Value::Object(out)
        }
        Value::Array(items) => Value::Array(items.into_iter().map(redact_json_value).collect()),
        Value::String(s) => Value::String(redact_string(&s)),
        other => other,
    }
}

pub async fn record_audit_event(
    conn: &mut PgConnection,
    actor_user_id: Option<Uuid>,
    entity_type: &str,
    entity_id: &str,
    action: &str,
    metadata: Value,
) -> Result<(), ApiError> {
    record_audit_event_scoped(
        conn,
        None,
        actor_user_id,
        entity_type,
        entity_id,
        action,
        metadata,
    )
    .await
}

pub async fn record_audit_event_scoped(
    conn: &mut PgConnection,
    demo_id: Option<Uuid>,
    actor_user_id: Option<Uuid>,
    entity_type: &str,
    entity_id: &str,
    action: &str,
    metadata: Value,
) -> Result<(), ApiError> {
    let redacted = redact_json_value(metadata);
    sqlx::query(
        "INSERT INTO audit_events (demo_id, actor_user_id, entity_type, entity_id, action, metadata)
         VALUES ($1, $2, $3, $4, $5, $6)",
    )
    .bind(demo_id)
    .bind(actor_user_id)
    .bind(entity_type)
    .bind(entity_id)
    .bind(action)
    .bind(redacted)
    .execute(&mut *conn)
    .await
    .map_err(|_| ApiError::internal("failed to record audit event"))?;

    Ok(())
}

#[derive(Debug, Serialize)]
pub struct AuditEventDto {
    pub id: i64,
    pub actor_user_id: Option<Uuid>,
    pub entity_type: String,
    pub entity_id: String,
    pub action: String,
    pub metadata: Value,
    pub created_at: String,
}

#[derive(Debug, Serialize)]
pub struct AuditTimelineDto {
    pub items: Vec<AuditEventDto>,
}

pub async fn list_crate_audit_events(
    State(state): State<AppState>,
    auth_user: AuthUser,
    Path(crate_id): Path<Uuid>,
) -> Result<Json<AuditTimelineDto>, ApiError> {
    let mut conn = state
        .pool
        .acquire()
        .await
        .map_err(|_| ApiError::internal("failed to acquire db connection"))?;

    let crate_demo_id: Option<Uuid> =
        sqlx::query_scalar("SELECT demo_id FROM crates WHERE id = $1")
            .bind(crate_id)
            .fetch_optional(&mut *conn)
            .await
            .map_err(|_| ApiError::internal("failed to check crate scope"))?
            .flatten();
    if crate_demo_id != auth_user.demo_id {
        return Err(ApiError::not_found("CRATE_NOT_FOUND", "Crate not found."));
    }

    let detail = load_crate_detail(&mut conn, crate_id).await?;
    let is_member =
        detail.host_id == auth_user.id || detail.seats.iter().any(|s| s.user_id == auth_user.id);
    if !is_member {
        return Err(ApiError::forbidden(
            "FORBIDDEN",
            "You do not have access to this crate's audit timeline.",
        ));
    }

    let rows = sqlx::query(
        "SELECT id, actor_user_id, entity_type, entity_id, action, metadata,
                to_char(created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS created_at
         FROM audit_events
         WHERE demo_id IS NOT DISTINCT FROM $2 AND entity_type = 'crate' AND entity_id = $1
         ORDER BY id ASC",
    )
    .bind(crate_id.to_string())
    .bind(auth_user.demo_id)
    .fetch_all(&mut *conn)
    .await
    .map_err(|_| ApiError::internal("failed to load crate audit events"))?;

    let items = rows
        .into_iter()
        .map(|row| {
            let raw_meta: Value = row
                .try_get("metadata")
                .map_err(|_| ApiError::internal("invalid audit row"))?;
            Ok(AuditEventDto {
                id: row
                    .try_get("id")
                    .map_err(|_| ApiError::internal("invalid audit row"))?,
                actor_user_id: row
                    .try_get("actor_user_id")
                    .map_err(|_| ApiError::internal("invalid audit row"))?,
                entity_type: row
                    .try_get("entity_type")
                    .map_err(|_| ApiError::internal("invalid audit row"))?,
                entity_id: row
                    .try_get("entity_id")
                    .map_err(|_| ApiError::internal("invalid audit row"))?,
                action: row
                    .try_get("action")
                    .map_err(|_| ApiError::internal("invalid audit row"))?,
                metadata: redact_json_value(raw_meta),
                created_at: row
                    .try_get("created_at")
                    .map_err(|_| ApiError::internal("invalid audit row"))?,
            })
        })
        .collect::<Result<Vec<_>, ApiError>>()?;

    Ok(Json(AuditTimelineDto { items }))
}

#[cfg(test)]
mod tests {
    use super::redact_json_value;
    use serde_json::json;

    #[test]
    fn redacts_keys_emails_and_tokens() {
        let input = json!({
            "email": "alice@example.com",
            "license_key": "FORGE-1234-ABCD",
            "payment_method_token": "pm_tok_visa_4242",
            "note": "sent to bob@example.org with enc:v1:secret",
            "crate_state": "OPEN"
        });
        let out = redact_json_value(input);
        assert_eq!(out["email"], "[REDACTED_EMAIL]");
        assert_eq!(out["license_key"], "[REDACTED]");
        assert_eq!(out["payment_method_token"], "[REDACTED]");
        assert_eq!(out["note"], "sent to bob@example.org with enc:v1:secret");
        assert_eq!(out["crate_state"], "OPEN");

        let bare = redact_json_value(json!("bob@example.org"));
        assert_eq!(bare, json!("[REDACTED_EMAIL]"));

        let tok = redact_json_value(json!("pm_tok_visa_4242"));
        assert_eq!(tok, json!("[REDACTED]"));
    }
}
