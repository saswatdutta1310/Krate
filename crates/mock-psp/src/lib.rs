use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use psp::{
    AuthorizeRequest, CaptureRequest, PaymentProvider, ProviderPayment, ProviderPaymentStatus,
    PspError, RefundRequest, VoidRequest,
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

#[derive(Debug, Default)]
struct MockPspState {
    payments: HashMap<String, StoredPayment>,
    idempotency: HashMap<String, IdempotencyEntry>,
}

#[derive(Debug, Clone, Default)]
pub struct MockPsp {
    state: Arc<Mutex<MockPspState>>,
}

impl MockPsp {
    pub fn new() -> Self {
        Self::default()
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

        let res = if req.payment_method_token.starts_with("pm_decline") {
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
            Ok(payment)
        };

        Self::record_idempotency(
            &mut guard,
            "authorize",
            &req.idempotency_key,
            fingerprint,
            res.clone(),
        );
        res
    }

    async fn capture(&self, req: CaptureRequest) -> Result<ProviderPayment, PspError> {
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

        let now = Instant::now();
        let res = match guard.payments.get_mut(&req.psp_payment_id) {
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
                    stored.payment.captured_amount = Some(req.amount);
                    Ok(stored.payment.clone())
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
                    Ok(stored.payment.clone())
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
                    return Err(PspError::InvalidState("payment has not been captured".into()));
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
                    stored.payment.refunded_amount = Some(req.amount);
                    Ok(stored.payment.clone())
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
