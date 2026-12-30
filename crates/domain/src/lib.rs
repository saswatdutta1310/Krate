#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Money {
    pub amount: i64,
    pub currency: String,
}

impl Money {
    pub fn new(amount: i64, currency: impl Into<String>) -> Self {
        Self {
            amount,
            currency: currency.into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Money;

    #[test]
    fn money_stores_minor_units_and_currency() {
        let price = Money::new(1999, "USD");
        assert_eq!(price.amount, 1999);
        assert_eq!(price.currency, "USD");
    }
}
