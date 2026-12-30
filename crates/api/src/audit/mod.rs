use serde_json::{Map, Value};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::error::ApiError;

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
    let redacted = redact_json_value(metadata);
    sqlx::query(
        "INSERT INTO audit_events (demo_id, actor_user_id, entity_type, entity_id, action, metadata)
         VALUES (NULL, $1, $2, $3, $4, $5)",
    )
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
