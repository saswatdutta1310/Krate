use crate::error::DomainError;
use crate::money::Money;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PriceTier {
    pub min_qty: u32,
    pub unit_price: Money,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PriceSchedule {
    tiers: Vec<PriceTier>,
}

impl PriceSchedule {
    pub fn try_new(tiers: Vec<PriceTier>) -> Result<Self, DomainError> {
        if tiers.is_empty() {
            return Err(DomainError::EmptyPriceSchedule);
        }

        let mut prev_qty: Option<u32> = None;
        let mut prev_price: Option<i64> = None;
        let expected_currency = &tiers[0].unit_price.currency;

        for tier in &tiers {
            if tier.min_qty == 0 {
                return Err(DomainError::InvalidTierQuantity(tier.min_qty));
            }
            if tier.unit_price.amount <= 0 {
                return Err(DomainError::InvalidAmount(tier.unit_price.amount));
            }
            if &tier.unit_price.currency != expected_currency {
                return Err(DomainError::CurrencyMismatch {
                    expected: expected_currency.to_string(),
                    actual: tier.unit_price.currency.to_string(),
                });
            }
            if let Some(pq) = prev_qty {
                if tier.min_qty <= pq {
                    return Err(DomainError::NonIncreasingTierQuantity {
                        previous: pq,
                        next: tier.min_qty,
                    });
                }
            }
            if let Some(pp) = prev_price {
                if tier.unit_price.amount > pp {
                    return Err(DomainError::RisingTierPrice {
                        previous: pp,
                        next: tier.unit_price.amount,
                    });
                }
            }
            prev_qty = Some(tier.min_qty);
            prev_price = Some(tier.unit_price.amount);
        }

        Ok(Self { tiers })
    }

    pub fn validate_for_crate(&self, crate_min_seats: u32) -> Result<(), DomainError> {
        let first_min_qty = self.tiers[0].min_qty;
        if first_min_qty > crate_min_seats {
            return Err(DomainError::FirstTierExceedsMinSeats {
                first_min_qty,
                crate_min_seats,
            });
        }
        Ok(())
    }

    pub fn price_for_seats(&self, seats: u32) -> Result<Money, DomainError> {
        let first_min_qty = self.tiers[0].min_qty;
        if seats < first_min_qty {
            return Err(DomainError::SeatCountBelowFirstTier {
                seats,
                first_min_qty,
            });
        }

        let tier = self.tiers.iter().rev().find(|t| t.min_qty <= seats).ok_or(
            DomainError::SeatCountBelowFirstTier {
                seats,
                first_min_qty,
            },
        )?;

        Ok(tier.unit_price.clone())
    }

    pub fn authorized_price(&self, crate_min_seats: u32) -> Result<Money, DomainError> {
        self.validate_for_crate(crate_min_seats)?;
        self.price_for_seats(crate_min_seats)
    }

    pub fn tiers(&self) -> &[PriceTier] {
        &self.tiers
    }
}

#[cfg(test)]
mod tests {
    use super::{PriceSchedule, PriceTier};
    use crate::error::DomainError;
    use crate::money::Money;

    fn sample_schedule() -> PriceSchedule {
        PriceSchedule::try_new(vec![
            PriceTier {
                min_qty: 1,
                unit_price: Money::try_new(4900, "USD").expect("usd"),
            },
            PriceTier {
                min_qty: 5,
                unit_price: Money::try_new(3900, "USD").expect("usd"),
            },
            PriceTier {
                min_qty: 15,
                unit_price: Money::try_new(2900, "USD").expect("usd"),
            },
        ])
        .expect("valid schedule")
    }

    #[test]
    fn selects_largest_tier_min_qty_le_seats() {
        let schedule = sample_schedule();
        assert_eq!(schedule.price_for_seats(1).expect("1").amount, 4900);
        assert_eq!(schedule.price_for_seats(4).expect("4").amount, 4900);
        assert_eq!(schedule.price_for_seats(5).expect("5").amount, 3900);
        assert_eq!(schedule.price_for_seats(14).expect("14").amount, 3900);
        assert_eq!(schedule.price_for_seats(15).expect("15").amount, 2900);
        assert_eq!(schedule.price_for_seats(25).expect("25").amount, 2900);
    }

    #[test]
    fn rejects_rising_tier_price() {
        let res = PriceSchedule::try_new(vec![
            PriceTier {
                min_qty: 1,
                unit_price: Money::try_new(2000, "USD").expect("usd"),
            },
            PriceTier {
                min_qty: 5,
                unit_price: Money::try_new(2500, "USD").expect("usd"),
            },
        ]);
        assert!(matches!(res, Err(DomainError::RisingTierPrice { .. })));
    }

    #[test]
    fn rejects_first_tier_above_crate_min_seats() {
        let schedule = PriceSchedule::try_new(vec![PriceTier {
            min_qty: 5,
            unit_price: Money::try_new(3900, "USD").expect("usd"),
        }])
        .expect("valid");
        assert!(matches!(
            schedule.authorized_price(3),
            Err(DomainError::FirstTierExceedsMinSeats { .. })
        ));
    }
}
