use domain::Money;
use mock_psp::MockPsp;

fn service_label() -> String {
    let zero = Money::try_new(0, "USD").unwrap_or_else(|_| unreachable!());
    let _psp = MockPsp::new();
    format!("stackcrate-mock-psp ({})", zero.currency)
}

fn main() {
    println!("{}", service_label());
}

#[cfg(test)]
mod tests {
    use super::service_label;

    #[test]
    fn service_label_formats() {
        assert_eq!(service_label(), "stackcrate-mock-psp (USD)");
    }
}
