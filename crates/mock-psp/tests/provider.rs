use std::time::Instant;

use domain::Money;
use mock_psp::{FaultConfig, MockPsp};
use psp::{
    verify_webhook_signature, AuthorizeRequest, CaptureRequest, PaymentProvider,
    ProviderPaymentStatus, PspError, RefundRequest, VoidRequest,
};

fn usd(amount: i64) -> Money {
    Money::try_new(amount, "USD").expect("valid usd")
}

#[tokio::test]
async fn authorize_partial_capture_lookup_and_refund_lifecycle() {
    let psp = MockPsp::with_webhook_secret("whsec_test_1");

    let auth = psp
        .authorize(AuthorizeRequest {
            payment_method_token: "pm_tok_visa".into(),
            amount: usd(4900),
            idempotency_key: "auth:1".into(),
            hold_ttl_seconds: None,
        })
        .await
        .expect("authorize");
    assert_eq!(auth.status, ProviderPaymentStatus::Authorized);
    assert_eq!(auth.authorized_amount, usd(4900));

    let captured = psp
        .capture(CaptureRequest {
            psp_payment_id: auth.psp_payment_id.clone(),
            amount: usd(3900),
            idempotency_key: "capture:1".into(),
        })
        .await
        .expect("capture");
    assert_eq!(captured.status, ProviderPaymentStatus::Captured);
    assert_eq!(captured.captured_amount, Some(usd(3900)));

    let looked_up = psp.lookup(&auth.psp_payment_id).await.expect("lookup");
    assert_eq!(looked_up, captured);

    let refunded = psp
        .refund(RefundRequest {
            psp_payment_id: auth.psp_payment_id.clone(),
            amount: usd(3900),
            idempotency_key: "refund:1".into(),
        })
        .await
        .expect("refund");
    assert_eq!(refunded.status, ProviderPaymentStatus::Refunded);
    assert_eq!(refunded.refunded_amount, Some(usd(3900)));

    let webhooks = psp.drain_webhooks();
    assert_eq!(webhooks.len(), 3);
    for wh in &webhooks {
        verify_webhook_signature("whsec_test_1", &wh.signature_header, &wh.body)
            .expect("valid webhook signature");
    }
}

#[tokio::test]
async fn authorize_and_void_lifecycle() {
    let psp = MockPsp::new();
    let auth = psp
        .authorize(AuthorizeRequest {
            payment_method_token: "pm_tok_visa".into(),
            amount: usd(2500),
            idempotency_key: "auth:void1".into(),
            hold_ttl_seconds: None,
        })
        .await
        .expect("authorize");

    let voided = psp
        .void(VoidRequest {
            psp_payment_id: auth.psp_payment_id.clone(),
            idempotency_key: "void:void1".into(),
        })
        .await
        .expect("void");
    assert_eq!(voided.status, ProviderPaymentStatus::Voided);

    // Capturing a voided payment fails with InvalidState.
    let err = psp
        .capture(CaptureRequest {
            psp_payment_id: auth.psp_payment_id,
            amount: usd(2500),
            idempotency_key: "capture:void1".into(),
        })
        .await
        .expect_err("capture after void must fail");
    assert!(matches!(err, PspError::InvalidState(_)));
}

#[tokio::test]
async fn idempotency_replay_and_conflict() {
    let psp = MockPsp::new();
    let req = AuthorizeRequest {
        payment_method_token: "pm_tok_visa".into(),
        amount: usd(3000),
        idempotency_key: "auth:idem1".into(),
        hold_ttl_seconds: None,
    };

    let first = psp.authorize(req.clone()).await.expect("first");
    let replay = psp.authorize(req).await.expect("replay");
    assert_eq!(first, replay);
    // Only 1 webhook should be emitted for the single operation.
    assert_eq!(psp.drain_webhooks().len(), 1);

    // Reusing same key with different amount returns IdempotencyConflict.
    let conflict = psp
        .authorize(AuthorizeRequest {
            payment_method_token: "pm_tok_visa".into(),
            amount: usd(4000),
            idempotency_key: "auth:idem1".into(),
            hold_ttl_seconds: None,
        })
        .await
        .expect_err("conflict");
    assert!(matches!(conflict, PspError::IdempotencyConflict(_)));
}

#[tokio::test]
async fn hold_expiry_rejects_late_capture() {
    let psp = MockPsp::new();
    let auth = psp
        .authorize(AuthorizeRequest {
            payment_method_token: "pm_tok_visa".into(),
            amount: usd(2000),
            idempotency_key: "auth:exp".into(),
            hold_ttl_seconds: Some(0),
        })
        .await
        .expect("authorize");

    let err = psp
        .capture(CaptureRequest {
            psp_payment_id: auth.psp_payment_id.clone(),
            amount: usd(2000),
            idempotency_key: "capture:exp".into(),
        })
        .await
        .expect_err("expired hold");
    assert!(matches!(err, PspError::Declined(_)));

    let looked = psp.lookup(&auth.psp_payment_id).await.expect("lookup");
    assert_eq!(looked.status, ProviderPaymentStatus::Expired);
}

#[tokio::test]
async fn fault_injection_decline_delay_timeout_and_webhooks() {
    let psp = MockPsp::with_webhook_secret("whsec_faults");

    // 1. Forced decline + delay
    psp.set_faults(FaultConfig {
        decline_next_authorize: true,
        delay_ms: Some(15),
        ..Default::default()
    });
    let start = Instant::now();
    let declined = psp
        .authorize(AuthorizeRequest {
            payment_method_token: "pm_tok_visa".into(),
            amount: usd(1500),
            idempotency_key: "auth:f1".into(),
            hold_ttl_seconds: None,
        })
        .await
        .expect_err("declined");
    assert!(matches!(declined, PspError::Declined(_)));
    assert!(start.elapsed().as_millis() >= 10);

    // 2. Timeout after success -> caller sees Timeout, lookup reveals Authorized
    psp.set_faults(FaultConfig {
        timeout_after_success: true,
        ..Default::default()
    });
    let timed_out = psp
        .authorize(AuthorizeRequest {
            payment_method_token: "pm_tok_visa".into(),
            amount: usd(2900),
            idempotency_key: "auth:f2".into(),
            hold_ttl_seconds: None,
        })
        .await
        .expect_err("timeout");
    assert_eq!(timed_out, PspError::Timeout);

    // Replaying the same idempotency_key returns the succeeded Authorized payment!
    let reconciled = psp
        .authorize(AuthorizeRequest {
            payment_method_token: "pm_tok_visa".into(),
            amount: usd(2900),
            idempotency_key: "auth:f2".into(),
            hold_ttl_seconds: None,
        })
        .await
        .expect("reconcile via idempotency");
    assert_eq!(reconciled.status, ProviderPaymentStatus::Authorized);
    assert_eq!(
        psp.lookup(&reconciled.psp_payment_id)
            .await
            .expect("lookup")
            .status,
        ProviderPaymentStatus::Authorized
    );
    psp.drain_webhooks();

    // 3. Duplicate & out-of-order webhooks
    psp.set_faults(FaultConfig {
        duplicate_webhooks: true,
        out_of_order_webhooks: true,
        ..Default::default()
    });
    let auth2 = psp
        .authorize(AuthorizeRequest {
            payment_method_token: "pm_tok_visa".into(),
            amount: usd(3500),
            idempotency_key: "auth:f3".into(),
            hold_ttl_seconds: None,
        })
        .await
        .expect("auth2");
    psp.capture(CaptureRequest {
        psp_payment_id: auth2.psp_payment_id,
        amount: usd(3500),
        idempotency_key: "capture:f3".into(),
    })
    .await
    .expect("capture2");

    let events = psp.drain_webhooks();
    // 2 operations * 2 duplicates = 4 events, reversed so payment.captured comes first
    assert_eq!(events.len(), 4);
    assert_eq!(events[0].payload.event_type, "payment.captured");
    assert_eq!(events[1].payload.event_type, "payment.captured");
    assert_eq!(events[0].payload.event_id, events[1].payload.event_id);
    assert_eq!(events[2].payload.event_type, "payment.authorized");
    assert_eq!(events[3].payload.event_type, "payment.authorized");
    for ev in &events {
        verify_webhook_signature("whsec_faults", &ev.signature_header, &ev.body)
            .expect("valid signature");
    }
}
