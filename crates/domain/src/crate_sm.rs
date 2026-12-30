use crate::error::DomainError;

pub const MAX_CRATE_SEATS: u32 = 25;
pub const MAX_CRATE_DURATION_HOURS: u32 = 48;
pub const IN_FLIGHT_GRACE_SECONDS: u64 = 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CrateConfig {
    pub min_seats: u32,
    pub max_seats: u32,
    pub duration_hours: u32,
}

impl CrateConfig {
    pub fn try_new(
        min_seats: u32,
        max_seats: u32,
        duration_hours: u32,
    ) -> Result<Self, DomainError> {
        if min_seats == 0 {
            return Err(DomainError::InvalidCrateConfig("min_seats must be >= 1"));
        }
        if max_seats < min_seats {
            return Err(DomainError::InvalidCrateConfig(
                "max_seats must be >= min_seats",
            ));
        }
        if max_seats > MAX_CRATE_SEATS {
            return Err(DomainError::InvalidCrateConfig("max_seats must be <= 25"));
        }
        if duration_hours == 0 || duration_hours > MAX_CRATE_DURATION_HOURS {
            return Err(DomainError::InvalidCrateConfig(
                "duration_hours must be between 1 and 48",
            ));
        }
        Ok(Self {
            min_seats,
            max_seats,
            duration_hours,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CrateState {
    Open,
    Locked,
    Expired,
    Cancelled,
    Capturing,
    Completed,
    Unwinding,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CrateEvent {
    SeatAuthorized {
        authorized_seats: u32,
        max_seats: u32,
    },
    DeadlineReached {
        authorized_seats: u32,
        min_seats: u32,
    },
    HostCancelled,
    StartCapture,
    CapturesResolved {
        captured_seats: u32,
        min_seats: u32,
    },
    UnwindCompleted,
}

impl CrateEvent {
    fn label(self) -> &'static str {
        match self {
            Self::SeatAuthorized { .. } => "SeatAuthorized",
            Self::DeadlineReached { .. } => "DeadlineReached",
            Self::HostCancelled => "HostCancelled",
            Self::StartCapture => "StartCapture",
            Self::CapturesResolved { .. } => "CapturesResolved",
            Self::UnwindCompleted => "UnwindCompleted",
        }
    }
}

impl CrateState {
    pub fn is_terminal(self) -> bool {
        matches!(
            self,
            Self::Expired | Self::Cancelled | Self::Completed | Self::Failed
        )
    }

    pub fn can_leave_seat(self) -> bool {
        self == Self::Open
    }

    pub fn should_void_late_authorization(self, within_grace_window: bool) -> bool {
        !within_grace_window || self != Self::Open
    }

    pub fn transition(self, event: CrateEvent) -> Result<Self, DomainError> {
        match (self, event) {
            (
                Self::Open,
                CrateEvent::SeatAuthorized {
                    authorized_seats,
                    max_seats,
                },
            ) => {
                if authorized_seats >= max_seats {
                    Ok(Self::Locked)
                } else {
                    Ok(Self::Open)
                }
            }
            (
                Self::Open,
                CrateEvent::DeadlineReached {
                    authorized_seats,
                    min_seats,
                },
            ) => {
                if authorized_seats >= min_seats {
                    Ok(Self::Locked)
                } else {
                    Ok(Self::Expired)
                }
            }
            (Self::Open, CrateEvent::HostCancelled) => Ok(Self::Cancelled),
            (Self::Locked, CrateEvent::StartCapture) => Ok(Self::Capturing),
            (
                Self::Capturing,
                CrateEvent::CapturesResolved {
                    captured_seats,
                    min_seats,
                },
            ) => {
                if captured_seats >= min_seats {
                    Ok(Self::Completed)
                } else {
                    Ok(Self::Unwinding)
                }
            }
            (Self::Unwinding, CrateEvent::UnwindCompleted) => Ok(Self::Failed),
            _ => Err(DomainError::InvalidCrateTransition {
                from: self,
                event: event.label(),
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{CrateConfig, CrateEvent, CrateState};
    use crate::error::DomainError;

    #[test]
    fn validates_crate_bounds() {
        assert!(CrateConfig::try_new(2, 25, 48).is_ok());
        assert!(matches!(
            CrateConfig::try_new(2, 26, 24),
            Err(DomainError::InvalidCrateConfig(_))
        ));
        assert!(matches!(
            CrateConfig::try_new(2, 10, 49),
            Err(DomainError::InvalidCrateConfig(_))
        ));
    }

    #[test]
    fn happy_path_locks_captures_and_completes() {
        let s = CrateState::Open
            .transition(CrateEvent::SeatAuthorized {
                authorized_seats: 5,
                max_seats: 5,
            })
            .expect("lock");
        assert_eq!(s, CrateState::Locked);

        let s = s.transition(CrateEvent::StartCapture).expect("capturing");
        assert_eq!(s, CrateState::Capturing);

        let s = s
            .transition(CrateEvent::CapturesResolved {
                captured_seats: 4,
                min_seats: 3,
            })
            .expect("completed");
        assert_eq!(s, CrateState::Completed);
        assert!(s.is_terminal());
    }

    #[test]
    fn unwinds_to_failed_when_captured_below_min() {
        let s = CrateState::Open
            .transition(CrateEvent::DeadlineReached {
                authorized_seats: 3,
                min_seats: 3,
            })
            .expect("lock")
            .transition(CrateEvent::StartCapture)
            .expect("capture")
            .transition(CrateEvent::CapturesResolved {
                captured_seats: 2,
                min_seats: 3,
            })
            .expect("unwinding");
        assert_eq!(s, CrateState::Unwinding);

        let s = s.transition(CrateEvent::UnwindCompleted).expect("failed");
        assert_eq!(s, CrateState::Failed);
        assert!(s.is_terminal());
    }

    #[test]
    fn rejects_invalid_transitions_and_late_authorizations() {
        assert!(matches!(
            CrateState::Completed.transition(CrateEvent::HostCancelled),
            Err(DomainError::InvalidCrateTransition { .. })
        ));
        assert!(CrateState::Expired.should_void_late_authorization(true));
        assert!(CrateState::Open.should_void_late_authorization(false));
        assert!(!CrateState::Open.should_void_late_authorization(true));
    }
}
