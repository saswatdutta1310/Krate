use std::fmt;

use crate::crate_sm::CrateState;
use crate::payment_sm::PaymentState;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DomainError {
    InvalidCurrency(String),
    InvalidAmount(i64),
    CurrencyMismatch {
        expected: String,
        actual: String,
    },
    ArithmeticOverflow,
    EmptyPriceSchedule,
    InvalidTierQuantity(u32),
    NonIncreasingTierQuantity {
        previous: u32,
        next: u32,
    },
    RisingTierPrice {
        previous: i64,
        next: i64,
    },
    FirstTierExceedsMinSeats {
        first_min_qty: u32,
        crate_min_seats: u32,
    },
    SeatCountBelowFirstTier {
        seats: u32,
        first_min_qty: u32,
    },
    InvalidCrateConfig(&'static str),
    InvalidCrateTransition {
        from: CrateState,
        event: &'static str,
    },
    InvalidPaymentTransition {
        from: PaymentState,
        event: &'static str,
    },
    EmptyCaptureSeats,
    ChargedExceedsAuthorized {
        charged: i64,
        authorized: i64,
    },
}

impl fmt::Display for DomainError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidCurrency(c) => write!(f, "invalid currency code: {c}"),
            Self::InvalidAmount(a) => write!(f, "invalid monetary amount: {a}"),
            Self::CurrencyMismatch { expected, actual } => {
                write!(f, "currency mismatch: expected {expected}, got {actual}")
            }
            Self::ArithmeticOverflow => write!(f, "monetary arithmetic overflow"),
            Self::EmptyPriceSchedule => write!(f, "price schedule must have at least one tier"),
            Self::InvalidTierQuantity(q) => write!(f, "invalid tier min_qty: {q}"),
            Self::NonIncreasingTierQuantity { previous, next } => {
                write!(f, "tier min_qty {next} must be greater than {previous}")
            }
            Self::RisingTierPrice { previous, next } => {
                write!(
                    f,
                    "tier price {next} must not exceed previous tier price {previous}"
                )
            }
            Self::FirstTierExceedsMinSeats {
                first_min_qty,
                crate_min_seats,
            } => {
                write!(
                    f,
                    "first tier min_qty ({first_min_qty}) exceeds crate min_seats ({crate_min_seats})"
                )
            }
            Self::SeatCountBelowFirstTier {
                seats,
                first_min_qty,
            } => {
                write!(
                    f,
                    "seat count ({seats}) is below first tier min_qty ({first_min_qty})"
                )
            }
            Self::InvalidCrateConfig(msg) => write!(f, "invalid crate config: {msg}"),
            Self::InvalidCrateTransition { from, event } => {
                write!(f, "invalid crate transition from {from:?} on {event}")
            }
            Self::InvalidPaymentTransition { from, event } => {
                write!(f, "invalid payment transition from {from:?} on {event}")
            }
            Self::EmptyCaptureSeats => write!(f, "capture decision requires at least one seat"),
            Self::ChargedExceedsAuthorized {
                charged,
                authorized,
            } => {
                write!(
                    f,
                    "charged amount ({charged}) exceeds authorized ceiling ({authorized})"
                )
            }
        }
    }
}

impl std::error::Error for DomainError {}
