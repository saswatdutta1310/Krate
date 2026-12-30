use domain::{
    decide_partial_capture, CaptureDecision, CaptureOutcome, CrateEvent, CrateState, Money,
    PaymentEvent, PaymentState, PriceSchedule, PriceTier, SeatCaptureResult,
};
use proptest::prelude::*;

fn arb_schedule() -> impl Strategy<Value = PriceSchedule> {
    prop::collection::vec((1u32..=5u32, 100i64..=50_000i64), 1..=5).prop_map(|pairs| {
        let mut tiers = Vec::with_capacity(pairs.len());
        let mut current_qty = 0u32;
        let mut prices: Vec<i64> = pairs.iter().map(|(_, p)| *p).collect();
        prices.sort_by(|a, b| b.cmp(a));
        for ((delta_qty, _), price) in pairs.into_iter().zip(prices) {
            current_qty = current_qty.saturating_add(delta_qty).min(25);
            if tiers
                .last()
                .is_some_and(|t: &PriceTier| t.min_qty >= current_qty)
            {
                break;
            }
            tiers.push(PriceTier {
                min_qty: current_qty,
                unit_price: Money::try_new(price, "USD").expect("valid money"),
            });
        }
        PriceSchedule::try_new(tiers).expect("valid schedule")
    })
}

fn arb_crate_event() -> impl Strategy<Value = CrateEvent> {
    prop_oneof![
        (0u32..=25, 1u32..=25).prop_map(|(authorized_seats, max_seats)| {
            CrateEvent::SeatAuthorized {
                authorized_seats,
                max_seats,
            }
        }),
        (0u32..=25, 1u32..=25).prop_map(|(authorized_seats, min_seats)| {
            CrateEvent::DeadlineReached {
                authorized_seats,
                min_seats,
            }
        }),
        Just(CrateEvent::HostCancelled),
        Just(CrateEvent::StartCapture),
        (0u32..=25, 1u32..=25).prop_map(|(captured_seats, min_seats)| {
            CrateEvent::CapturesResolved {
                captured_seats,
                min_seats,
            }
        }),
        Just(CrateEvent::UnwindCompleted),
    ]
}

fn arb_payment_event() -> impl Strategy<Value = PaymentEvent> {
    prop_oneof![
        Just(PaymentEvent::AuthorizeSucceeded),
        Just(PaymentEvent::AuthorizeFailed),
        Just(PaymentEvent::TimedOut),
        Just(PaymentEvent::BeginCapture),
        Just(PaymentEvent::CaptureSucceeded),
        Just(PaymentEvent::CaptureFailed),
        Just(PaymentEvent::BeginVoid),
        Just(PaymentEvent::VoidSucceeded),
        Just(PaymentEvent::VoidFailed),
        Just(PaymentEvent::BeginRefund),
        Just(PaymentEvent::RefundSucceeded),
        Just(PaymentEvent::RefundFailed),
    ]
}

proptest! {
    #[test]
    fn price_never_rises_as_seats_increase(
        schedule in arb_schedule(),
        s1 in 1u32..=25,
        s2 in 1u32..=25,
    ) {
        let first_min = schedule.tiers()[0].min_qty;
        let low = s1.min(s2).max(first_min);
        let high = s1.max(s2).max(first_min);
        let p_low = schedule.price_for_seats(low).expect("price at low");
        let p_high = schedule.price_for_seats(high).expect("price at high");
        prop_assert!(p_high.amount <= p_low.amount);
    }

    #[test]
    fn charged_price_never_exceeds_authorized_ceiling(
        schedule in arb_schedule(),
        extra_min in 0u32..=10,
        extra_seats in 0usize..=15,
        outcomes in prop::collection::vec(prop::bool::ANY, 1..=25),
    ) {
        let first_min = schedule.tiers()[0].min_qty;
        let min_seats = first_min.saturating_add(extra_min).min(25);
        let authorized_ceiling = schedule.authorized_price(min_seats).expect("authorized price");

        let total_seats = (min_seats as usize + extra_seats).min(25);
        let mut seats = Vec::with_capacity(total_seats);
        for i in 0..total_seats {
            let captured = outcomes.get(i).copied().unwrap_or(true);
            seats.push(SeatCaptureResult {
                seat_id: format!("seat-{i}"),
                authorized_amount: authorized_ceiling.clone(),
                outcome: if captured { CaptureOutcome::Captured } else { CaptureOutcome::Failed },
            });
        }

        let decision = decide_partial_capture(min_seats, &schedule, &seats).expect("decision");
        if let CaptureDecision::Complete { final_unit_price, .. } = decision {
            prop_assert!(final_unit_price.amount <= authorized_ceiling.amount);
        }
    }

    #[test]
    fn terminal_crate_states_never_change(
        state in prop_oneof![
            Just(CrateState::Expired),
            Just(CrateState::Cancelled),
            Just(CrateState::Completed),
            Just(CrateState::Failed),
        ],
        event in arb_crate_event(),
    ) {
        prop_assert!(state.is_terminal());
        prop_assert!(state.transition(event).is_err());
    }

    #[test]
    fn terminal_payment_states_never_change(
        state in prop_oneof![
            Just(PaymentState::Voided),
            Just(PaymentState::Refunded),
            Just(PaymentState::Failed),
        ],
        event in arb_payment_event(),
    ) {
        prop_assert!(state.is_terminal());
        prop_assert!(state.transition(event).is_err());
    }
}
