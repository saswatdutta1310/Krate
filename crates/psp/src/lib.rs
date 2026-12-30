pub mod error;
pub mod webhook;

use async_trait::async_trait;
use domain::Money;
use serde::{Deserialize, Serialize};

pub use error::PspError;
pub use webhook::{sign_webhook_payload, verify_webhook_signature, WebhookPayload};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ProviderPaymentStatus {
    Authorized,
    Captured,
    Voided,
    Refunded,
    Declined,
    Expired,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderPayment {
    pub psp_payment_id: String,
    pub status: ProviderPaymentStatus,
    pub authorized_amount: Money,
    pub captured_amount: Option<Money>,
    pub refunded_amount: Option<Money>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthorizeRequest {
    pub payment_method_token: String,
    pub amount: Money,
    pub idempotency_key: String,
    pub hold_ttl_seconds: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaptureRequest {
    pub psp_payment_id: String,
    pub amount: Money,
    pub idempotency_key: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VoidRequest {
    pub psp_payment_id: String,
    pub idempotency_key: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefundRequest {
    pub psp_payment_id: String,
    pub amount: Money,
    pub idempotency_key: String,
}

#[async_trait]
pub trait PaymentProvider: Send + Sync {
    async fn authorize(&self, req: AuthorizeRequest) -> Result<ProviderPayment, PspError>;
    async fn capture(&self, req: CaptureRequest) -> Result<ProviderPayment, PspError>;
    async fn void(&self, req: VoidRequest) -> Result<ProviderPayment, PspError>;
    async fn refund(&self, req: RefundRequest) -> Result<ProviderPayment, PspError>;
    async fn lookup(&self, psp_payment_id: &str) -> Result<ProviderPayment, PspError>;
}

pub fn authorize_request_amount(amount: &Money) -> i64 {
    amount.amount
}

#[cfg(test)]
mod tests {
    use super::authorize_request_amount;
    use domain::Money;

    #[test]
    fn authorize_request_uses_minor_units() {
        let money = Money::try_new(2500, "USD").expect("valid money");
        assert_eq!(authorize_request_amount(&money), 2500);
    }
}
