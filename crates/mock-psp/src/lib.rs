use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use psp::{
    sign_webhook_payload, AuthorizeRequest, CaptureRequest, PaymentProvider, ProviderPayment,
    ProviderPaymentStatus, PspError, RefundRequest, VoidRequest, WebhookPayload,
};
use uuid::Uuid;

const DEFAULT_HOLD_TTL_SECONDS: u64 = 48 * 3600 + 60;

#[derive(Debug, Clone)]
struct StoredPayment {
    payment: ProviderPayment,
    hold_expires_at: Instant,
}

#[derive(Debug, Clone)]
struct IdempotencyEntry {
    fingerprint: String,
    result: Result<ProviderPayment, PspError>,
}

#[derive(Debug, Clone, Default)]
pub struct FaultConfig {
    pub decline_next_authorize: bool,
    pub decline_next_capture: bool,
    pub delay_ms: Option<u64>,
    pub timeout_after_success: bool,
    pub duplicate_webhooks: bool,
    pub out_of_order_webhooks: bool,
}

#[derive(Debug, Clone)]
pub struct SignedWebhook {
    pub signature_header: String,
    pub body: Vec<u8>,
    pub payload: WebhookPayload,
}

#[derive(Debug)]
struct MockPspState {
    payments: HashMap<String, StoredPayment>,
    idempotency: HashMap<String, IdempotencyEntry>,
    webhook_secret: String,
    webhooks: Vec<SignedWebhook>,
    faults: FaultConfig,
}

impl Default for MockPspState {
    fn default() -> Self {
        Self {
            payments: HashMap::new(),
            idempotency: HashMap::new(),
            webhook_secret: "whsec_mock_dev".to_string(),
            webhooks: Vec::new(),
            faults: FaultConfig::default(),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct MockPsp {
    state: Arc<Mutex<MockPspState>>,
}

impl MockPsp {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_webhook_secret(secret: impl Into<String>) -> Self {
        let psp = Self::new();
        psp.lock_state().webhook_secret = secret.into();
        psp
    }

    pub fn set_faults(&self, faults: FaultConfig) {
        self.lock_state().faults = faults;
    }

    pub fn drain_webhooks(&self) -> Vec<SignedWebhook> {
        let mut guard = self.lock_state();
        let mut events = std::mem::take(&mut guard.webhooks);
        if guard.faults.out_of_order_webhooks {
            events.reverse();
        }
        events
    }

    async fn maybe_delay(&self) {
        let delay = self.lock_state().faults.delay_ms;
        if let Some(ms) = delay {
            tokio::time::sleep(Duration::from_millis(ms)).await;
        }
    }

    fn emit_webhook(
        guard: &mut MockPspState,
        event_type: &str,
        payment: &ProviderPayment,
        amount: i64,
        currency: &str,
    ) {
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| i64::try_from(d.as_secs()).unwrap_or(0))
            .unwrap_or(0);
        let payload = WebhookPayload {
            event_id: format!("whk_mock_{}", Uuid::new_v4().simple()),
            event_type: event_type.to_string(),
            psp_payment_id: payment.psp_payment_id.clone(),
            status: payment.status,
            amount,
            currency: currency.to_string(),
            occurred_at: ts.to_string(),
        };
        if let Ok(body) = serde_json::to_vec(&payload) {
            if let Ok(signature_header) = sign_webhook_payload(&guard.webhook_secret, ts, &body) {
                let signed = SignedWebhook {
                    signature_header,
                    body,
                    payload,
                };
                guard.webhooks.push(signed.clone());
                if guard.faults.duplicate_webhooks {
                    guard.webhooks.push(signed);
                }
            }
        }
    }

    fn lock_state(&self) -> std::sync::MutexGuard<'_, MockPspState> {
        match self.state.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        }
    }

    fn check_idempotency(
        guard: &MockPspState,
        op: &str,
        key: &str,
        fingerprint: &str,
    ) -> Option<Result<ProviderPayment, PspError>> {
        let composite = format!("{op}:{key}");
        guard.idempotency.get(&composite).map(|entry| {
            if entry.fingerprint != fingerprint {
                Err(PspError::IdempotencyConflict(format!(
                    "idempotency key {key} reused with different parameters"
                )))
            } else {
                entry.result.clone()
            }
        })
    }

    fn record_idempotency(
        guard: &mut MockPspState,
        op: &str,
        key: &str,
        fingerprint: String,
        result: Result<ProviderPayment, PspError>,
    ) {
        let composite = format!("{op}:{key}");
        guard.idempotency.insert(
            composite,
            IdempotencyEntry {
                fingerprint,
                result,
            },
        );
    }
}

#[async_trait]
impl PaymentProvider for MockPsp {
    async fn authorize(&self, req: AuthorizeRequest) -> Result<ProviderPayment, PspError> {
        self.maybe_delay().await;
        let fingerprint = format!(
            "{}:{}:{}",
            req.payment_method_token, req.amount.amount, req.amount.currency
        );

        let mut guard = self.lock_state();
        if let Some(cached) =
            Self::check_idempotency(&guard, "authorize", &req.idempotency_key, &fingerprint)
        {
            return cached;
        }

        let force_decline = std::mem::take(&mut guard.faults.decline_next_authorize);
        let timeout_after = std::mem::take(&mut guard.faults.timeout_after_success);

        let res = if force_decline || req.payment_method_token.starts_with("pm_decline") {
            Err(PspError::Declined("card declined".into()))
        } else {
            let psp_payment_id = format!("pay_mock_{}", Uuid::new_v4().simple());
            let ttl = req.hold_ttl_seconds.unwrap_or(DEFAULT_HOLD_TTL_SECONDS);
            let payment = ProviderPayment {
                psp_payment_id: psp_payment_id.clone(),
                status: ProviderPaymentStatus::Authorized,
                authorized_amount: req.amount,
                captured_amount: None,
                refunded_amount: None,
            };
            guard.payments.insert(
                psp_payment_id,
                StoredPayment {
                    payment: payment.clone(),
                    hold_expires_at: Instant::now() + Duration::from_secs(ttl),
                },
            );
            Self::emit_webhook(
                &mut guard,
                "payment.authorized",
                &payment,
                payment.authorized_amount.amount,
                payment.authorized_amount.currency.as_str(),
            );
            Ok(payment)
        };

        Self::record_idempotency(
            &mut guard,
            "authorize",
            &req.idempotency_key,
            fingerprint,
            res.clone(),
        );
        if timeout_after && res.is_ok() {
            return Err(PspError::Timeout);
        }
        res
    }

    async fn capture(&self, req: CaptureRequest) -> Result<ProviderPayment, PspError> {
        self.maybe_delay().await;
        let fingerprint = format!(
            "{}:{}:{}",
            req.psp_payment_id, req.amount.amount, req.amount.currency
        );

        let mut guard = self.lock_state();
        if let Some(cached) =
            Self::check_idempotency(&guard, "capture", &req.idempotency_key, &fingerprint)
        {
            return cached;
        }

        let force_decline = std::mem::take(&mut guard.faults.decline_next_capture);
        let timeout_after = std::mem::take(&mut guard.faults.timeout_after_success);

        let now = Instant::now();
        let res = if force_decline {
            Err(PspError::Declined(
                "capture declined by fault injection".into(),
            ))
        } else {
            match guard.payments.get_mut(&req.psp_payment_id) {
                None => Err(PspError::NotFound(req.psp_payment_id.clone())),
                Some(stored) => {
                    if stored.payment.status != ProviderPaymentStatus::Authorized {
                        Err(PspError::InvalidState(format!(
                            "cannot capture payment in status {:?}",
                            stored.payment.status
                        )))
                    } else if now >= stored.hold_expires_at {
                        stored.payment.status = ProviderPaymentStatus::Expired;
                        Err(PspError::Declined("authorization hold expired".into()))
                    } else if req.amount.currency != stored.payment.authorized_amount.currency
                        || req.amount.amount <= 0
                        || req.amount.amount > stored.payment.authorized_amount.amount
                    {
                        Err(PspError::InvalidState(
                            "capture amount exceeds authorized amount or currency mismatch".into(),
                        ))
                    } else {
                        stored.payment.status = ProviderPaymentStatus::Captured;
                        stored.payment.captured_amount = Some(req.amount.clone());
                        let captured_payment = stored.payment.clone();
                        Self::emit_webhook(
                            &mut guard,
                            "payment.captured",
                            &captured_payment,
                            req.amount.amount,
                            req.amount.currency.as_str(),
                        );
                        Ok(captured_payment)
                    }
                }
            }
        };

        Self::record_idempotency(
            &mut guard,
            "capture",
            &req.idempotency_key,
            fingerprint,
            res.clone(),
        );
        if timeout_after && res.is_ok() {
            return Err(PspError::Timeout);
        }
        res
    }

    async fn void(&self, req: VoidRequest) -> Result<ProviderPayment, PspError> {
        let fingerprint = req.psp_payment_id.clone();

        let mut guard = self.lock_state();
        if let Some(cached) =
            Self::check_idempotency(&guard, "void", &req.idempotency_key, &fingerprint)
        {
            return cached;
        }

        let res = match guard.payments.get_mut(&req.psp_payment_id) {
            None => Err(PspError::NotFound(req.psp_payment_id.clone())),
            Some(stored) => {
                if stored.payment.status != ProviderPaymentStatus::Authorized {
                    Err(PspError::InvalidState(format!(
                        "cannot void payment in status {:?}",
                        stored.payment.status
                    )))
                } else {
                    stored.payment.status = ProviderPaymentStatus::Voided;
                    let voided_payment = stored.payment.clone();
                    Self::emit_webhook(
                        &mut guard,
                        "payment.voided",
                        &voided_payment,
                        voided_payment.authorized_amount.amount,
                        voided_payment.authorized_amount.currency.as_str(),
                    );
                    Ok(voided_payment)
                }
            }
        };

        Self::record_idempotency(
            &mut guard,
            "void",
            &req.idempotency_key,
            fingerprint,
            res.clone(),
        );
        res
    }

    async fn refund(&self, req: RefundRequest) -> Result<ProviderPayment, PspError> {
        let fingerprint = format!(
            "{}:{}:{}",
            req.psp_payment_id, req.amount.amount, req.amount.currency
        );

        let mut guard = self.lock_state();
        if let Some(cached) =
            Self::check_idempotency(&guard, "refund", &req.idempotency_key, &fingerprint)
        {
            return cached;
        }

        let res = match guard.payments.get_mut(&req.psp_payment_id) {
            None => Err(PspError::NotFound(req.psp_payment_id.clone())),
            Some(stored) => {
                let Some(captured) = stored.payment.captured_amount.as_ref() else {
                    return Err(PspError::InvalidState(
                        "payment has not been captured".into(),
                    ));
                };
                if stored.payment.status != ProviderPaymentStatus::Captured {
                    Err(PspError::InvalidState(format!(
                        "cannot refund payment in status {:?}",
                        stored.payment.status
                    )))
                } else if req.amount.currency != captured.currency
                    || req.amount.amount <= 0
                    || req.amount.amount > captured.amount
                {
                    Err(PspError::InvalidState(
                        "refund amount exceeds captured amount or currency mismatch".into(),
                    ))
                } else {
                    stored.payment.status = ProviderPaymentStatus::Refunded;
                    stored.payment.refunded_amount = Some(req.amount.clone());
                    let refunded_payment = stored.payment.clone();
                    Self::emit_webhook(
                        &mut guard,
                        "payment.refunded",
                        &refunded_payment,
                        req.amount.amount,
                        req.amount.currency.as_str(),
                    );
                    Ok(refunded_payment)
                }
            }
        };

        Self::record_idempotency(
            &mut guard,
            "refund",
            &req.idempotency_key,
            fingerprint,
            res.clone(),
        );
        res
    }

    async fn lookup(&self, psp_payment_id: &str) -> Result<ProviderPayment, PspError> {
        let guard = self.lock_state();
        guard
            .payments
            .get(psp_payment_id)
            .map(|s| s.payment.clone())
            .ok_or_else(|| PspError::NotFound(psp_payment_id.to_string()))
    }
}
