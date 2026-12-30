use crate::error::DomainError;
use crate::money::Money;
use crate::pricing::PriceSchedule;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureOutcome {
    Captured,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeatCaptureResult {
    pub seat_id: String,
    pub authorized_amount: Money,
    pub outcome: CaptureOutcome,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CaptureDecision {
    Complete {
        final_unit_price: Money,
        issued_seat_ids: Vec<String>,
        dropped_seat_ids: Vec<String>,
    },
    Unwind {
        refund_seat_ids: Vec<String>,
        failed_seat_ids: Vec<String>,
    },
}

pub fn decide_partial_capture(
    min_seats: u32,
    schedule: &PriceSchedule,
    seats: &[SeatCaptureResult],
) -> Result<CaptureDecision, DomainError> {
    if seats.is_empty() {
        return Err(DomainError::EmptyCaptureSeats);
    }

    schedule.validate_for_crate(min_seats)?;
    let locked_seat_count =
        u32::try_from(seats.len()).map_err(|_| DomainError::ArithmeticOverflow)?;
    let final_unit_price = schedule.price_for_seats(locked_seat_count)?;

    let mut captured_ids = Vec::new();
    let mut failed_ids = Vec::new();

    for seat in seats {
        if seat.authorized_amount.currency != final_unit_price.currency {
            return Err(DomainError::CurrencyMismatch {
                expected: final_unit_price.currency.to_string(),
                actual: seat.authorized_amount.currency.to_string(),
            });
        }
        if final_unit_price.amount > seat.authorized_amount.amount {
            return Err(DomainError::ChargedExceedsAuthorized {
                charged: final_unit_price.amount,
                authorized: seat.authorized_amount.amount,
            });
        }
        match seat.outcome {
            CaptureOutcome::Captured => captured_ids.push(seat.seat_id.clone()),
            CaptureOutcome::Failed => failed_ids.push(seat.seat_id.clone()),
        }
    }

    let captured_count =
        u32::try_from(captured_ids.len()).map_err(|_| DomainError::ArithmeticOverflow)?;
    if captured_count >= min_seats {
        Ok(CaptureDecision::Complete {
            final_unit_price,
            issued_seat_ids: captured_ids,
            dropped_seat_ids: failed_ids,
        })
    } else {
        Ok(CaptureDecision::Unwind {
            refund_seat_ids: captured_ids,
            failed_seat_ids: failed_ids,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{decide_partial_capture, CaptureDecision, CaptureOutcome, SeatCaptureResult};
    use crate::error::DomainError;
    use crate::money::Money;
    use crate::pricing::{PriceSchedule, PriceTier};

    fn sample_schedule() -> PriceSchedule {
        PriceSchedule::try_new(vec![
            PriceTier {
                min_qty: 2,
                unit_price: Money::try_new(4000, "USD").expect("usd"),
            },
            PriceTier {
                min_qty: 4,
                unit_price: Money::try_new(3000, "USD").expect("usd"),
            },
        ])
        .expect("schedule")
    }

    fn seat(id: &str, authorized: i64, outcome: CaptureOutcome) -> SeatCaptureResult {
        SeatCaptureResult {
            seat_id: id.to_string(),
            authorized_amount: Money::try_new(authorized, "USD").expect("usd"),
            outcome,
        }
    }

    #[test]
    fn keeps_locked_price_and_drops_failed_seats_when_captured_ge_min() {
        let schedule = sample_schedule();
        let seats = vec![
            seat("s1", 4000, CaptureOutcome::Captured),
            seat("s2", 4000, CaptureOutcome::Captured),
            seat("s3", 4000, CaptureOutcome::Captured),
            seat("s4", 4000, CaptureOutcome::Failed),
        ];
        let decision = decide_partial_capture(3, &schedule, &seats).expect("decision");
        assert_eq!(
            decision,
            CaptureDecision::Complete {
                final_unit_price: Money::try_new(3000, "USD").expect("usd"),
                issued_seat_ids: vec!["s1".into(), "s2".into(), "s3".into()],
                dropped_seat_ids: vec!["s4".into()],
            }
        );
    }

    #[test]
    fn unwinds_and_refunds_captured_seats_when_captured_lt_min() {
        let schedule = sample_schedule();
        let seats = vec![
            seat("s1", 4000, CaptureOutcome::Captured),
            seat("s2", 4000, CaptureOutcome::Failed),
            seat("s3", 4000, CaptureOutcome::Failed),
        ];
        let decision = decide_partial_capture(2, &schedule, &seats).expect("decision");
        assert_eq!(
            decision,
            CaptureDecision::Unwind {
                refund_seat_ids: vec!["s1".into()],
                failed_seat_ids: vec!["s2".into(), "s3".into()],
            }
        );
    }

    #[test]
    fn rejects_if_charged_would_exceed_authorized_ceiling() {
        let schedule = sample_schedule();
        let seats = vec![
            seat("s1", 2500, CaptureOutcome::Captured),
            seat("s2", 2500, CaptureOutcome::Captured),
        ];
        assert!(matches!(
            decide_partial_capture(2, &schedule, &seats),
            Err(DomainError::ChargedExceedsAuthorized { .. })
        ));
    }
}
