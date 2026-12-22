//! `numeric` as [`rust_decimal::Decimal`], with the `rust_decimal` feature.
//!
//! `Decimal` holds up to 28 significant digits. A `numeric` it cannot hold
//! exactly, and `NaN` or the infinities, are decode errors, never rounded.

use rust_decimal::Decimal;

use crate::Value;
use crate::oid;
use crate::schema::SqlType;

scalar_type!(
    Decimal, "Decimal", SqlType::Numeric,
    element: oid::NUMERIC, arrays: [oid::array::NUMERIC],
    value: |decimal| Value::Numeric(decimal.to_string()),
    decode: [oid::NUMERIC] => |bytes| Decimal::from_str_exact(&numeric_text(bytes)?).ok(),
);

/// The decimal text of a binary `numeric`, or `None` for NaN, the
/// infinities and malformed input.
fn numeric_text(bytes: &[u8]) -> Option<String> {
    const NEGATIVE: u16 = 0x4000;
    let word = |index: usize| -> Option<[u8; 2]> { bytes.get(index..index + 2)?.try_into().ok() };
    let count = usize::try_from(i16::from_be_bytes(word(0)?)).ok()?;
    let weight = i32::from(i16::from_be_bytes(word(2)?));
    let sign = u16::from_be_bytes(word(4)?);
    let scale = usize::from(u16::from_be_bytes(word(6)?));
    if sign != 0 && sign != NEGATIVE || bytes.len() != 8 + count * 2 {
        return None;
    }
    let digits: Vec<i16> = (0..count)
        .map(|index| word(8 + index * 2).map(i16::from_be_bytes))
        .collect::<Option<_>>()?;
    if digits.iter().any(|digit| !(0..10_000).contains(digit)) {
        return None;
    }
    let digit = |position: i32| -> i16 {
        usize::try_from(position)
            .ok()
            .and_then(|position| digits.get(position).copied())
            .unwrap_or(0)
    };

    let mut text = String::new();
    if sign == NEGATIVE {
        text.push('-');
    }
    if weight < 0 {
        text.push('0');
    } else {
        text.push_str(&digit(0).to_string());
        for position in 1..=weight {
            text.push_str(&format!("{:04}", digit(position)));
        }
    }
    if scale > 0 {
        let mut fraction = String::new();
        let mut position = weight + 1;
        while fraction.len() < scale {
            fraction.push_str(&format!("{:04}", digit(position)));
            position += 1;
        }
        text.push('.');
        text.push_str(&fraction[..scale]);
    }
    Some(text)
}

#[cfg(test)]
mod tests {
    use crate::decode::value::sealed::Decode;

    use super::*;

    fn decimal(text: &str) -> Decimal {
        text.parse().unwrap()
    }

    fn binary(count: i16, weight: i16, sign: u16, scale: u16, digits: &[i16]) -> Vec<u8> {
        let mut bytes = [
            count.to_be_bytes(),
            weight.to_be_bytes(),
            sign.to_be_bytes(),
            scale.to_be_bytes(),
        ]
        .concat();
        for digit in digits {
            bytes.extend_from_slice(&digit.to_be_bytes());
        }
        bytes
    }

    #[test]
    fn numeric_digits_become_decimal_text() {
        assert_eq!(
            numeric_text(&binary(3, 1, 0, 3, &[1, 2345, 6780])).as_deref(),
            Some("12345.678")
        );
        assert_eq!(
            numeric_text(&binary(1, -1, 0x4000, 4, &[1])).as_deref(),
            Some("-0.0001")
        );
        assert_eq!(
            numeric_text(&binary(0, 0, 0, 2, &[])).as_deref(),
            Some("0.00")
        );
        assert_eq!(
            numeric_text(&binary(1, 2, 0, 0, &[7])).as_deref(),
            Some("700000000")
        );
        assert_eq!(numeric_text(&binary(0, 0, 0xC000, 0, &[])), None);
    }

    #[test]
    fn decimals_decode_exactly_or_fail() {
        assert_eq!(
            Decimal::decode(oid::NUMERIC, true, Some(&binary(2, 0, 0, 2, &[12, 5000]))).ok(),
            Some(decimal("12.50"))
        );
        let too_precise = binary(9, 0, 0, 32, &[1, 1, 1, 1, 1, 1, 1, 1, 1]);
        assert!(Decimal::decode(oid::NUMERIC, true, Some(&too_precise)).is_err());
        let nan = binary(0, 0, 0xC000, 0, &[]);
        assert!(Decimal::decode(oid::NUMERIC, true, Some(&nan)).is_err());
        assert_eq!(
            Value::from(decimal("-1.20")),
            Value::Numeric("-1.20".to_owned())
        );
    }
}
