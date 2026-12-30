use crate::error::DomainError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PaymentState {
    Authorizing,
    Authorized,
    Capturing,
    Captured,
    Voiding,
    Voided,
    Refunding,
    Refunded,
    Failed,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaymentEvent {
    AuthorizeSucceeded,
    AuthorizeFailed,
    TimedOut,
    BeginCapture,
    CaptureSucceeded,
    CaptureFailed,
    BeginVoid,
    VoidSucceeded,
    VoidFailed,
    BeginRefund,
    RefundSucceeded,
    RefundFailed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutboundAction {
    Authorize,
    Capture,
    Void,
    Refund,
}

pub fn outbound_idempotency_key(action: OutboundAction, payment_id: &str) -> String {
    let prefix = match action {
        OutboundAction::Authorize => "authorize",
        OutboundAction::Capture => "capture",
        OutboundAction::Void => "void",
        OutboundAction::Refund => "refund",
    };
    format!("{prefix}:{payment_id}")
}

impl PaymentEvent {
    fn label(self) -> &'static str {
        match self {
            Self::AuthorizeSucceeded => "AuthorizeSucceeded",
            Self::AuthorizeFailed => "AuthorizeFailed",
            Self::TimedOut => "TimedOut",
            Self::BeginCapture => "BeginCapture",
            Self::CaptureSucceeded => "CaptureSucceeded",
            Self::CaptureFailed => "CaptureFailed",
            Self::BeginVoid => "BeginVoid",
            Self::VoidSucceeded => "VoidSucceeded",
            Self::VoidFailed => "VoidFailed",
            Self::BeginRefund => "BeginRefund",
            Self::RefundSucceeded => "RefundSucceeded",
            Self::RefundFailed => "RefundFailed",
        }
    }
}

impl PaymentState {
    pub fn is_terminal(self) -> bool {
        matches!(self, Self::Voided | Self::Refunded | Self::Failed)
    }

    pub fn needs_reconciliation(self) -> bool {
        self == Self::Unknown
    }

    pub fn transition(self, event: PaymentEvent) -> Result<Self, DomainError> {
        match (self, event) {
            (Self::Authorizing | Self::Unknown, PaymentEvent::AuthorizeSucceeded) => {
                Ok(Self::Authorized)
            }
            (Self::Authorizing | Self::Unknown, PaymentEvent::AuthorizeFailed) => Ok(Self::Failed),
            (
                Self::Authorizing | Self::Capturing | Self::Voiding | Self::Refunding,
                PaymentEvent::TimedOut,
            ) => Ok(Self::Unknown),
            (Self::Authorized, PaymentEvent::BeginCapture) => Ok(Self::Capturing),
            (Self::Capturing | Self::Unknown, PaymentEvent::CaptureSucceeded) => Ok(Self::Captured),
            (Self::Capturing | Self::Unknown, PaymentEvent::CaptureFailed) => Ok(Self::Failed),
            (Self::Authorized, PaymentEvent::BeginVoid) => Ok(Self::Voiding),
            (Self::Voiding | Self::Unknown, PaymentEvent::VoidSucceeded) => Ok(Self::Voided),
            (Self::Voiding | Self::Unknown, PaymentEvent::VoidFailed) => Ok(Self::Failed),
            (Self::Captured, PaymentEvent::BeginRefund) => Ok(Self::Refunding),
            (Self::Refunding | Self::Unknown, PaymentEvent::RefundSucceeded) => Ok(Self::Refunded),
            (Self::Refunding | Self::Unknown, PaymentEvent::RefundFailed) => Ok(Self::Failed),
            _ => Err(DomainError::InvalidPaymentTransition {
                from: self,
                event: event.label(),
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{outbound_idempotency_key, OutboundAction, PaymentEvent, PaymentState};
    use crate::error::DomainError;

    #[test]
    fn timeout_moves_in_flight_payment_to_unknown_and_reconciles() {
        let state = PaymentState::Authorizing
            .transition(PaymentEvent::TimedOut)
            .expect("timeout -> unknown");
        assert_eq!(state, PaymentState::Unknown);
        assert!(state.needs_reconciliation());

        let reconciled = state
            .transition(PaymentEvent::AuthorizeSucceeded)
            .expect("reconcile -> authorized");
        assert_eq!(reconciled, PaymentState::Authorized);
    }

    #[test]
    fn captured_can_refund_to_terminal_refunded() {
        let state = PaymentState::Authorized
            .transition(PaymentEvent::BeginCapture)
            .expect("capturing")
            .transition(PaymentEvent::CaptureSucceeded)
            .expect("captured")
            .transition(PaymentEvent::BeginRefund)
            .expect("refunding")
            .transition(PaymentEvent::RefundSucceeded)
            .expect("refunded");
        assert_eq!(state, PaymentState::Refunded);
        assert!(state.is_terminal());
    }

    #[test]
    fn terminal_states_reject_further_transitions() {
        for terminal in [
            PaymentState::Voided,
            PaymentState::Refunded,
            PaymentState::Failed,
        ] {
            assert!(matches!(
                terminal.transition(PaymentEvent::BeginCapture),
                Err(DomainError::InvalidPaymentTransition { .. })
            ));
        }
    }

    #[test]
    fn deterministic_outbound_idempotency_key_format() {
        assert_eq!(
            outbound_idempotency_key(OutboundAction::Capture, "pay_123"),
            "capture:pay_123"
        );
    }
}
