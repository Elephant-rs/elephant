//! Encoding of parameter values for `Parse` and `Bind`.
//!
//! Values whose PostgreSQL type Elephant knows are sent in binary with their
//! type declared, so the server never reinterprets them. Binary is exact for
//! floats, `numeric` and time values, and compact for `bytea`, `uuid` and
//! arrays.
//!
//! Text and NULL are sent with an unspecified type, so the server infers it
//! from the statement. That lets text fill columns of types Elephant has no
//! Rust type for, and PostgreSQL enums.

use crate::oid;
use crate::protocol::ProtocolError;
use crate::value::{Array, Value};

/// A parameter ready for the wire.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct EncodedParameter {
    pub(crate) type_oid: u32,
    pub(crate) binary: bool,
    /// `None` is SQL NULL.
    pub(crate) bytes: Option<Vec<u8>>,
}

/// Encodes the parameter at `position` (counted from 1).
pub(crate) fn encode(position: usize, value: &Value) -> Result<EncodedParameter, ProtocolError> {
    let invalid = |reason| ProtocolError::InvalidParameter { position, reason };
    Ok(match value {
        Value::Null => EncodedParameter {
            type_oid: oid::UNSPECIFIED,
            binary: false,
            bytes: None,
        },
        Value::Text(text) => EncodedParameter {
            type_oid: oid::UNSPECIFIED,
            binary: false,
            bytes: Some(text.as_bytes().to_vec()),
        },
        value => EncodedParameter {
            type_oid: type_oid(value),
            binary: true,
            bytes: binary(value).map_err(invalid)?,
        },
    })
}

/// The type a value is declared with. Text and NULL have none.
fn type_oid(value: &Value) -> u32 {
    match value {
        Value::Null | Value::Text(_) => oid::UNSPECIFIED,
        Value::Bool(_) => oid::BOOL,
        Value::Int2(_) => oid::INT2,
        Value::Int4(_) => oid::INT4,
        Value::Int8(_) => oid::INT8,
        Value::Float4(_) => oid::FLOAT4,
        Value::Float8(_) => oid::FLOAT8,
        Value::Bytes(_) => oid::BYTEA,
        Value::Uuid(_) => oid::UUID,
        Value::Date(_) => oid::DATE,
        Value::Time(_) => oid::TIME,
        Value::Timestamp(_) => oid::TIMESTAMP,
        Value::TimestampTz(_) => oid::TIMESTAMPTZ,
        Value::Interval(_) => oid::INTERVAL,
        Value::Numeric(_) => oid::NUMERIC,
        Value::Json(_) => oid::JSONB,
        Value::Array(array) => array_oid(array.element_type()),
    }
}

/// The binary form of a value; `None` is NULL.
fn binary(value: &Value) -> Result<Option<Vec<u8>>, &'static str> {
    Ok(Some(match value {
        Value::Null => return Ok(None),
        Value::Text(text) => text.as_bytes().to_vec(),
        Value::Bool(value) => vec![u8::from(*value)],
        Value::Int2(value) => value.to_be_bytes().to_vec(),
        Value::Int4(value) => value.to_be_bytes().to_vec(),
        Value::Int8(value) => value.to_be_bytes().to_vec(),
        Value::Float4(value) => value.to_be_bytes().to_vec(),
        Value::Float8(value) => value.to_be_bytes().to_vec(),
        Value::Bytes(bytes) => bytes.clone(),
        Value::Uuid(bytes) => bytes.to_vec(),
        Value::Date(days) => days.to_be_bytes().to_vec(),
        Value::Time(microseconds)
        | Value::Timestamp(microseconds)
        | Value::TimestampTz(microseconds) => microseconds.to_be_bytes().to_vec(),
        Value::Interval(interval) => [
            interval.microseconds.to_be_bytes().as_slice(),
            &interval.days.to_be_bytes(),
            &interval.months.to_be_bytes(),
        ]
        .concat(),
        Value::Numeric(text) => numeric(text).ok_or("not a decimal number")?,
        // The jsonb binary format is a version byte followed by the text.
        Value::Json(text) if text.is_empty() => return Err("not a JSON value"),
        Value::Json(text) => [&[1_u8][..], text.as_bytes()].concat(),
        Value::Array(array) => self::array(array)?,
    }))
}

/// The array type of an element type, or unspecified for an unknown one.
fn array_oid(element: u32) -> u32 {
    match element {
        oid::BOOL => oid::array::BOOL,
        oid::BYTEA => oid::array::BYTEA,
        oid::INT2 => oid::array::INT2,
        oid::INT4 => oid::array::INT4,
        oid::INT8 => oid::array::INT8,
        oid::TEXT => oid::array::TEXT,
        oid::FLOAT4 => oid::array::FLOAT4,
        oid::FLOAT8 => oid::array::FLOAT8,
        oid::UUID => oid::array::UUID,
        oid::DATE => oid::array::DATE,
        oid::TIME => oid::array::TIME,
        oid::TIMESTAMP => oid::array::TIMESTAMP,
        oid::TIMESTAMPTZ => oid::array::TIMESTAMPTZ,
        oid::INTERVAL => oid::array::INTERVAL,
        oid::NUMERIC => oid::array::NUMERIC,
        oid::JSONB => oid::array::JSONB,
        _ => oid::UNSPECIFIED,
    }
}

/// The binary array format: dimensions, NULL flag, element type, the
/// length and lower bound of each dimension, then each element prefixed by
/// its length (-1 for NULL).
fn array(array: &Array) -> Result<Vec<u8>, &'static str> {
    let elements = array.elements();
    let length = i32::try_from(elements.len()).map_err(|_| "array too long")?;
    let has_nulls = elements.contains(&Value::Null);
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&i32::from(!elements.is_empty()).to_be_bytes());
    bytes.extend_from_slice(&i32::from(has_nulls).to_be_bytes());
    bytes.extend_from_slice(&array.element_type().to_be_bytes());
    if !elements.is_empty() {
        bytes.extend_from_slice(&length.to_be_bytes());
        bytes.extend_from_slice(&1_i32.to_be_bytes());
    }
    for element in elements {
        if matches!(element, Value::Array(_)) {
            return Err("nested arrays are not supported");
        }
        match binary(element)? {
            None => bytes.extend_from_slice(&(-1_i32).to_be_bytes()),
            Some(element) => {
                let length = i32::try_from(element.len()).map_err(|_| "array element too long")?;
                bytes.extend_from_slice(&length.to_be_bytes());
                bytes.extend_from_slice(&element);
            }
        }
    }
    Ok(bytes)
}

/// The binary `numeric` format: digit count, weight of the first digit,
/// sign, display scale, then base-10000 digits. Accepts `[+-]digits[.digits]`,
/// `NaN`, `Infinity` and `-Infinity`.
fn numeric(text: &str) -> Option<Vec<u8>> {
    const POSITIVE: u16 = 0x0000;
    const NEGATIVE: u16 = 0x4000;
    const NAN: u16 = 0xC000;
    const POSITIVE_INFINITY: u16 = 0xD000;
    const NEGATIVE_INFINITY: u16 = 0xF000;
    let special = |sign: u16| {
        Some(
            [
                0_i16.to_be_bytes(),
                0_i16.to_be_bytes(),
                sign.to_be_bytes(),
                [0, 0],
            ]
            .concat(),
        )
    };
    match text {
        "NaN" => return special(NAN),
        "Infinity" | "+Infinity" => return special(POSITIVE_INFINITY),
        "-Infinity" => return special(NEGATIVE_INFINITY),
        _ => {}
    }

    let (sign, unsigned) = match text.as_bytes().first()? {
        b'-' => (NEGATIVE, &text[1..]),
        b'+' => (POSITIVE, &text[1..]),
        _ => (POSITIVE, text),
    };
    let (integer, fraction) = unsigned.split_once('.').unwrap_or((unsigned, ""));
    let all_digits = |part: &str| part.bytes().all(|byte| byte.is_ascii_digit());
    if (integer.is_empty() && fraction.is_empty()) || !all_digits(integer) || !all_digits(fraction)
    {
        return None;
    }
    let scale = u16::try_from(fraction.len()).ok()?;

    // Align on the decimal point in groups of four digits.
    let integer_padding = (4 - integer.len() % 4) % 4;
    let fraction_padding = (4 - fraction.len() % 4) % 4;
    let digits: Vec<u8> = std::iter::repeat_n(b'0', integer_padding)
        .chain(integer.bytes())
        .chain(fraction.bytes())
        .chain(std::iter::repeat_n(b'0', fraction_padding))
        .collect();
    let mut groups: Vec<i16> = digits
        .chunks(4)
        .map(|group| {
            group
                .iter()
                .fold(0_i16, |value, digit| value * 10 + i16::from(digit - b'0'))
        })
        .collect();
    let integer_groups = (integer.len() + integer_padding) / 4;
    let mut weight = i16::try_from(integer_groups).ok()? - 1;

    let leading = groups.iter().take_while(|group| **group == 0).count();
    groups.drain(..leading);
    weight -= i16::try_from(leading).ok()?;
    while groups.last() == Some(&0) {
        groups.pop();
    }
    let (weight, sign) = if groups.is_empty() {
        (0, POSITIVE)
    } else {
        (weight, sign)
    };

    let mut bytes = Vec::with_capacity(8 + groups.len() * 2);
    bytes.extend_from_slice(&i16::try_from(groups.len()).ok()?.to_be_bytes());
    bytes.extend_from_slice(&weight.to_be_bytes());
    bytes.extend_from_slice(&sign.to_be_bytes());
    bytes.extend_from_slice(&scale.to_be_bytes());
    for group in groups {
        bytes.extend_from_slice(&group.to_be_bytes());
    }
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::Interval;

    fn encoded(value: Value) -> (u32, bool, Option<Vec<u8>>) {
        let encoded = encode(1, &value).unwrap();
        (encoded.type_oid, encoded.binary, encoded.bytes)
    }

    #[test]
    fn known_types_are_binary_with_their_oid() {
        assert_eq!(encoded(Value::Bool(true)), (16, true, Some(vec![1])));
        assert_eq!(encoded(Value::Int2(-2)), (21, true, Some(vec![0xff, 0xfe])));
        assert_eq!(
            encoded(Value::Int4(258)),
            (23, true, Some(vec![0, 0, 1, 2]))
        );
        assert_eq!(encoded(Value::Int8(-1)), (20, true, Some(vec![0xff; 8])));
        assert_eq!(
            encoded(Value::Float4(1.5)),
            (700, true, Some(vec![0x3f, 0xc0, 0, 0]))
        );
        assert_eq!(
            encoded(Value::Float8(-0.0)),
            (701, true, Some(vec![0x80, 0, 0, 0, 0, 0, 0, 0]))
        );
        assert_eq!(
            encoded(Value::Bytes(vec![0, 255])),
            (17, true, Some(vec![0, 255]))
        );
        assert_eq!(
            encoded(Value::Uuid([7; 16])),
            (2950, true, Some(vec![7; 16]))
        );
        assert_eq!(encoded(Value::Date(-1)), (1082, true, Some(vec![0xff; 4])));
        assert_eq!(
            encoded(Value::Interval(Interval::new(1, 2, 3))),
            (
                1186,
                true,
                Some([3_i64.to_be_bytes().as_slice(), &[0, 0, 0, 2], &[0, 0, 0, 1]].concat())
            )
        );
        assert_eq!(
            encoded(Value::Json("{}".to_owned())),
            (3802, true, Some(b"\x01{}".to_vec()))
        );
    }

    #[test]
    fn text_and_null_leave_the_type_to_the_server() {
        assert_eq!(
            encoded(Value::Text("2024-01-01".to_owned())),
            (0, false, Some(b"2024-01-01".to_vec()))
        );
        assert_eq!(encoded(Value::Null), (0, false, None));
    }

    fn numeric_groups(text: &str) -> Option<(i16, i16, u16, u16, Vec<i16>)> {
        let bytes = numeric(text)?;
        let word = |index: usize| [bytes[index], bytes[index + 1]];
        let count = i16::from_be_bytes(word(0));
        let digits = (0..usize::try_from(count).unwrap())
            .map(|index| i16::from_be_bytes(word(8 + index * 2)))
            .collect();
        Some((
            count,
            i16::from_be_bytes(word(2)),
            u16::from_be_bytes(word(4)),
            u16::from_be_bytes(word(6)),
            digits,
        ))
    }

    #[test]
    fn numeric_text_becomes_base_10000_digits() {
        assert_eq!(
            numeric_groups("12345.678"),
            Some((3, 1, 0, 3, vec![1, 2345, 6780]))
        );
        assert_eq!(numeric_groups("-0.0001"), Some((1, -1, 0x4000, 4, vec![1])));
        assert_eq!(numeric_groups("0.00"), Some((0, 0, 0, 2, vec![])));
        assert_eq!(numeric_groups("-0"), Some((0, 0, 0, 0, vec![])));
        assert_eq!(numeric_groups("10000"), Some((1, 1, 0, 0, vec![1])));
        assert_eq!(numeric_groups("NaN"), Some((0, 0, 0xC000, 0, vec![])));
        for invalid in ["", "-", ".", "1.2.3", "1e5", "abc", " 1"] {
            assert_eq!(numeric(invalid), None, "{invalid:?}");
        }
        assert!(matches!(
            encode(3, &Value::Numeric("x".to_owned())),
            Err(ProtocolError::InvalidParameter { position: 3, .. })
        ));
    }

    #[test]
    fn arrays_have_a_header_and_length_prefixed_elements() {
        let array = Value::Array(Array::new(oid::INT4, vec![Value::Int4(1), Value::Null]));
        let expected = [
            1_i32.to_be_bytes(),
            1_i32.to_be_bytes(),
            23_u32.to_be_bytes(),
            2_i32.to_be_bytes(),
            1_i32.to_be_bytes(),
            4_i32.to_be_bytes(),
            1_i32.to_be_bytes(),
            (-1_i32).to_be_bytes(),
        ]
        .concat();
        assert_eq!(encoded(array), (1007, true, Some(expected)));

        let empty = Value::Array(Array::new(oid::TEXT, Vec::new()));
        let expected = [
            0_i32.to_be_bytes(),
            0_i32.to_be_bytes(),
            25_u32.to_be_bytes(),
        ]
        .concat();
        assert_eq!(encoded(empty), (1009, true, Some(expected)));
    }
}
