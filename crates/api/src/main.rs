use domain::Money;
use psp::authorize_request_amount;

fn startup_banner() -> String {
    let sample = Money::new(0, "USD");
    let minor = authorize_request_amount(&sample);
    format!("stackcrate-api ready (minor={minor})")
}

fn main() {
    println!("{}", startup_banner());
}

#[cfg(test)]
mod tests {
    use super::startup_banner;

    #[test]
    fn startup_banner_formats() {
        assert_eq!(startup_banner(), "stackcrate-api ready (minor=0)");
    }
}
