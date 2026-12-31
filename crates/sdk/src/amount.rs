//! Token amounts as text.
//!
//! Every amount in this crate is a `u64` of base units, the way the chain
//! stores them. People do not type base units, so this module converts, and it
//! does it with integer arithmetic throughout. A `f64` holds 53 bits of
//! mantissa and a `u64` of USDC holds 64 bits of value, so parsing "1234.56"
//! through a float is a silent rounding error waiting for a large enough deal.

use crate::error::{Error, Result};

/// Decimal places on USDC, and on most stablecoins worth escrowing.
pub const USDC_DECIMALS: u8 = 6;

/// Reads a decimal amount into base units.
///
/// ```
/// use milestone_escrow::amount;
///
/// assert_eq!(amount::parse("25000", 6)?, 25_000_000_000);
/// assert_eq!(amount::parse("0.000001", 6)?, 1);
/// assert_eq!(amount::parse("1.5", 6)?, 1_500_000);
///
/// // More decimal places than the mint has is a typo, not something to round.
/// assert!(amount::parse("1.0000001", 6).is_err());
/// # Ok::<(), milestone_escrow::Error>(())
/// ```
///
/// Underscores are allowed as digit separators, since `25_000` is how the
/// figure reads in a deal file. A sign, an exponent, whitespace inside the
/// number and anything else are refused.
pub fn parse(input: &str, decimals: u8) -> Result<u64> {
    let trimmed = input.trim();
    let reject = |reason: &'static str| Error::Amount {
        input: input.to_owned(),
        decimals,
        reason,
    };

    if trimmed.is_empty() {
        return Err(reject("it is empty"));
    }

    let digits: String = trimmed.chars().filter(|c| *c != '_').collect();
    let (whole, fraction) = match digits.split_once('.') {
        Some((_, rest)) if rest.contains('.') => return Err(reject("it has two decimal points")),
        Some((whole, fraction)) => (whole, fraction),
        None => (digits.as_str(), ""),
    };

    if whole.is_empty() && fraction.is_empty() {
        return Err(reject("it has no digits"));
    }
    if !whole.chars().all(|c| c.is_ascii_digit()) || !fraction.chars().all(|c| c.is_ascii_digit()) {
        return Err(reject("it is not a plain decimal number"));
    }
    if fraction.len() > usize::from(decimals) {
        return Err(reject("it has more decimal places than the mint has"));
    }

    // Right-pad the fraction to the mint's precision, then the whole thing is
    // one integer: "1.5" with six decimals is 1_500000.
    let padded = format!("{whole}{fraction:0<width$}", width = usize::from(decimals));
    padded
        .parse::<u64>()
        .map_err(|_| reject("it does not fit in a u64 of base units"))
}

/// Reads a decimal USDC amount into base units.
pub fn parse_usdc(input: &str) -> Result<u64> {
    parse(input, USDC_DECIMALS)
}

/// Writes base units as a decimal amount.
///
/// Trailing zeroes in the fraction are dropped, and a whole amount comes back
/// without a decimal point at all, so round numbers read as round numbers.
///
/// ```
/// use milestone_escrow::amount;
///
/// assert_eq!(amount::format(25_000_000_000, 6), "25000");
/// assert_eq!(amount::format(1_500_000, 6), "1.5");
/// assert_eq!(amount::format(1, 6), "0.000001");
/// assert_eq!(amount::format(0, 6), "0");
/// ```
pub fn format(amount: u64, decimals: u8) -> String {
    let width = usize::from(decimals);
    if amount == 0 {
        return "0".to_owned();
    }

    // `10^20` is past `u64::MAX`, so a mint with twenty decimal places could
    // not express one whole token in base units. No such mint exists, and the
    // arm is here so this function is total rather than a panic in waiting.
    let Some(scale) = 10u64.checked_pow(u32::from(decimals)) else {
        let fraction = format!("{amount:0>width$}");
        return format!("0.{}", fraction.trim_end_matches('0'));
    };

    let (whole, fraction) = (amount / scale, amount % scale);
    if fraction == 0 {
        return whole.to_string();
    }

    let fraction = format!("{fraction:0>width$}");
    format!("{whole}.{}", fraction.trim_end_matches('0'))
}

/// Writes base units as a decimal USDC amount.
pub fn format_usdc(amount: u64) -> String {
    format(amount, USDC_DECIMALS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whole_amounts() {
        assert_eq!(parse_usdc("0").unwrap(), 0);
        assert_eq!(parse_usdc("1").unwrap(), 1_000_000);
        assert_eq!(parse_usdc("25000").unwrap(), 25_000_000_000);
    }

    #[test]
    fn separators_are_allowed_because_deal_files_use_them() {
        assert_eq!(parse_usdc("25_000").unwrap(), 25_000_000_000);
        assert_eq!(parse_usdc("1_000.50").unwrap(), 1_000_500_000);
    }

    #[test]
    fn short_and_long_fractions() {
        assert_eq!(parse_usdc("1.5").unwrap(), 1_500_000);
        assert_eq!(parse_usdc("1.000001").unwrap(), 1_000_001);
        assert_eq!(parse_usdc("0.000001").unwrap(), 1);
        assert_eq!(parse_usdc(".5").unwrap(), 500_000);
        assert_eq!(parse_usdc("1.").unwrap(), 1_000_000);
    }

    #[test]
    fn too_much_precision_is_refused_rather_than_rounded() {
        // Rounding here would mean a client silently paying a different amount
        // than the one in front of them.
        assert!(parse_usdc("1.0000001").is_err());
        assert!(parse("1.1", 0).is_err());
    }

    #[test]
    fn nonsense_is_refused() {
        for input in ["", "   ", ".", "abc", "-1", "1e6", "1 000", "1.2.3", "٣"] {
            assert!(parse_usdc(input).is_err(), "{input:?} should not parse");
        }
    }

    #[test]
    fn overflow_is_refused() {
        // u64::MAX of USDC base units is about 18.4 trillion whole tokens.
        assert!(parse_usdc("18446744073709.551615").is_ok());
        assert!(parse_usdc("18446744073709.551616").is_err());
        assert!(parse_usdc("99999999999999999").is_err());
    }

    #[test]
    fn formatting_drops_trailing_zeroes() {
        assert_eq!(format_usdc(0), "0");
        assert_eq!(format_usdc(1_000_000), "1");
        assert_eq!(format_usdc(1_500_000), "1.5");
        assert_eq!(format_usdc(1_000_001), "1.000001");
        assert_eq!(format_usdc(1), "0.000001");
        assert_eq!(format(42, 0), "42");
    }

    #[test]
    fn parse_and_format_round_trip() {
        for amount in [0, 1, 999_999, 1_000_000, 25_000_000_000, u64::MAX] {
            let text = format_usdc(amount);
            assert_eq!(parse_usdc(&text).unwrap(), amount, "round trip of {text}");
        }
    }
}
