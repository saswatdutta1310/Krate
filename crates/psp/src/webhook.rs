use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use sha2::Sha256;

use crate::error::PspError;
use crate::ProviderPaymentStatus;

type HmacSha256 = Hmac<Sha256>;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WebhookPayload {
    pub event_id: String,
    pub event_type: String,
    pub psp_payment_id: String,
    pub status: ProviderPaymentStatus,
    pub amount: i64,
    pub currency: String,
    pub occurred_at: String,
}

pub fn sign_webhook_payload(secret: &str, timestamp: i64, body: &[u8]) -> Result<String, PspError> {
    let mut mac = HmacSha256::new_from_slice(secret.as_bytes())
        .map_err(|_| PspError::InvalidSignature("invalid hmac key".into()))?;
    mac.update(timestamp.to_string().as_bytes());
    mac.update(b".");
    mac.update(body);
    let sig = hex::encode(mac.finalize().into_bytes());
    Ok(format!("t={timestamp},v1={sig}"))
}

pub fn verify_webhook_signature(
    secret: &str,
    signature_header: &str,
    body: &[u8],
) -> Result<i64, PspError> {
    let mut timestamp: Option<i64> = None;
    let mut sig_hex: Option<&str> = None;

    for part in signature_header.split(',') {
        let trimmed = part.trim();
        if let Some(t) = trimmed.strip_prefix("t=") {
            timestamp = t.parse::<i64>().ok();
        } else if let Some(v) = trimmed.strip_prefix("v1=") {
            sig_hex = Some(v);
        }
    }

    let (Some(ts), Some(sig)) = (timestamp, sig_hex) else {
        return Err(PspError::InvalidSignature(
            "missing t or v1 signature component".into(),
        ));
    };

    let expected_bytes = hex::decode(sig)
        .map_err(|_| PspError::InvalidSignature("malformed hex signature".into()))?;

    let mut mac = HmacSha256::new_from_slice(secret.as_bytes())
        .map_err(|_| PspError::InvalidSignature("invalid hmac key".into()))?;
    mac.update(ts.to_string().as_bytes());
    mac.update(b".");
    mac.update(body);

    mac.verify_slice(&expected_bytes)
        .map_err(|_| PspError::InvalidSignature("signature mismatch".into()))?;

    Ok(ts)
}

#[cfg(test)]
mod tests {
    use super::{sign_webhook_payload, verify_webhook_signature};

    #[test]
    fn signs_and_verifies_webhook_payload() {
        let body = br#"{"event_id":"whk_1"}"#;
        let header = sign_webhook_payload("whsec_test", 1_735_529_400, body).expect("sign");
        let ts = verify_webhook_signature("whsec_test", &header, body).expect("verify");
        assert_eq!(ts, 1_735_529_400);
        assert!(verify_webhook_signature("wrong", &header, body).is_err());
    }
}
