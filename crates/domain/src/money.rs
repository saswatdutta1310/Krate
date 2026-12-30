use std::fmt;

use crate::error::DomainError;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Currency([u8; 3]);

impl Currency {
    pub fn try_new(code: &str) -> Result<Self, DomainError> {
        let bytes = code.as_bytes();
        if bytes.len() != 3 || !bytes.iter().all(|b| b.is_ascii_uppercase()) {
            return Err(DomainError::InvalidCurrency(code.to_string()));
        }
        Ok(Self([bytes[0], bytes[1], bytes[2]]))
    }

    pub fn as_str(&self) -> &str {
        std::str::from_utf8(&self.0).unwrap_or("USD")
    }
}

impl fmt::Display for Currency {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Money {
    pub amount: i64,
    pub currency: Currency,
}

impl Money {
    pub fn try_new(amount: i64, currency: &str) -> Result<Self, DomainError> {
        if amount < 0 {
            return Err(DomainError::InvalidAmount(amount));
        }
        Ok(Self {
            amount,
            currency: Currency::try_new(currency)?,
        })
    }

    pub fn checked_add(&self, other: &Self) -> Result<Self, DomainError> {
        if self.currency != other.currency {
            return Err(DomainError::CurrencyMismatch {
                expected: self.currency.to_string(),
                actual: other.currency.to_string(),
            });
        }
        let amount = self
            .amount
            .checked_add(other.amount)
            .ok_or(DomainError::ArithmeticOverflow)?;
        Ok(Self {
            amount,
            currency: self.currency.clone(),
        })
    }

    pub fn checked_mul(&self, qty: u32) -> Result<Self, DomainError> {
        let amount = self
            .amount
            .checked_mul(i64::from(qty))
            .ok_or(DomainError::ArithmeticOverflow)?;
        Ok(Self {
            amount,
            currency: self.currency.clone(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{Currency, Money};
    use crate::error::DomainError;

    #[test]
    fn money_stores_minor_units_and_currency() {
        let price = Money::try_new(1999, "USD").expect("valid money");
        assert_eq!(price.amount, 1999);
        assert_eq!(price.currency.as_str(), "USD");
    }

    #[test]
    fn rejects_invalid_currency_and_negative_amount() {
        assert_eq!(
            Currency::try_new("usd"),
            Err(DomainError::InvalidCurrency("usd".to_string()))
        );
        assert_eq!(
            Money::try_new(-1, "USD"),
            Err(DomainError::InvalidAmount(-1))
        );
    }

    #[test]
    fn checked_add_rejects_currency_mismatch() {
        let usd = Money::try_new(100, "USD").expect("usd");
        let eur = Money::try_new(100, "EUR").expect("eur");
        assert!(matches!(
            usd.checked_add(&eur),
            Err(DomainError::CurrencyMismatch { .. })
        ));
    }
}
