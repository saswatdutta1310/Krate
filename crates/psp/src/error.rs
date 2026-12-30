use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PspError {
    Declined(String),
    Timeout,
    NotFound(String),
    InvalidState(String),
    IdempotencyConflict(String),
    InvalidSignature(String),
    Transport(String),
}

impl fmt::Display for PspError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Declined(msg) => write!(f, "payment declined: {msg}"),
            Self::Timeout => write!(f, "provider request timed out"),
            Self::NotFound(msg) => write!(f, "payment not found: {msg}"),
            Self::InvalidState(msg) => write!(f, "invalid payment state: {msg}"),
            Self::IdempotencyConflict(msg) => write!(f, "idempotency conflict: {msg}"),
            Self::InvalidSignature(msg) => write!(f, "invalid webhook signature: {msg}"),
            Self::Transport(msg) => write!(f, "provider transport error: {msg}"),
        }
    }
}

impl std::error::Error for PspError {}
