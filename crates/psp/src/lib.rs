use domain::Money;

pub fn authorize_request_amount(amount: &Money) -> i64 {
    amount.amount
}

#[cfg(test)]
mod tests {
    use super::authorize_request_amount;
    use domain::Money;

    #[test]
    fn authorize_request_uses_minor_units() {
        let money = Money::try_new(2500, "USD").expect("valid money");
        assert_eq!(authorize_request_amount(&money), 2500);
    }
}
