//! Text-format decoding of the supported PostgreSQL types.

use crate::oid;

/// Why a single value failed to decode, before the column is known.
pub enum Failure {
    UnexpectedNull,
    TypeMismatch,
    InvalidValue,
}

pub(crate) mod sealed {
    pub trait Decode: Sized {
        const RUST_TYPE: &'static str;

        fn decode(
            type_oid: u32,
            binary: bool,
            value: Option<&[u8]>,
        ) -> Result<Self, super::Failure>;
    }
}

/// A Rust type that a PostgreSQL result value can be decoded into.
///
/// Each type accepts only the PostgreSQL types that map to it exactly;
/// `integer` does not decode into `i64`, for example. NULL decodes only into
/// `Option<T>`.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a type Elephant decodes from one column",
    note = "rows of several columns decode into a tuple of the projection's types, or into a #[derive(Table)] struct after `select_all()`"
)]
pub trait Decode: sealed::Decode {}

/// Decodes a non-NULL value of one of the accepted type OIDs, in the
/// format the server sent it.
fn value<T>(
    type_oid: u32,
    value: Option<&[u8]>,
    accepted: &[u32],
    parse: impl FnOnce(&[u8]) -> Option<T>,
) -> Result<T, Failure> {
    if !accepted.contains(&type_oid) {
        return Err(Failure::TypeMismatch);
    }
    let value = value.ok_or(Failure::UnexpectedNull)?;
    parse(value).ok_or(Failure::InvalidValue)
}

/// Decodes a non-NULL value of a type Elephant reads only in binary, the
/// format it always requests for results.
pub(crate) fn binary_value<T>(
    type_oid: u32,
    binary: bool,
    data: Option<&[u8]>,
    accepted: &[u32],
    parse: impl FnOnce(&[u8]) -> Option<T>,
) -> Result<T, Failure> {
    if !accepted.contains(&type_oid) {
        return Err(Failure::TypeMismatch);
    }
    let data = data.ok_or(Failure::UnexpectedNull)?;
    if !binary {
        return Err(Failure::InvalidValue);
    }
    parse(data).ok_or(Failure::InvalidValue)
}

/// A big-endian fixed-size binary value.
pub(crate) fn be<const N: usize, T>(
    from_be_bytes: fn([u8; N]) -> T,
) -> impl Fn(&[u8]) -> Option<T> {
    move |value| value.try_into().ok().map(from_be_bytes)
}

fn utf8(value: &[u8]) -> Option<String> {
    String::from_utf8(value.to_vec()).ok()
}

fn parsed<T: std::str::FromStr>(value: &[u8]) -> Option<T> {
    std::str::from_utf8(value).ok()?.parse().ok()
}

macro_rules! decode {
    ($type:ty, $name:literal, [$($oid:expr),+], text: $text:expr, binary: $binary:expr) => {
        impl sealed::Decode for $type {
            const RUST_TYPE: &'static str = $name;

            fn decode(type_oid: u32, binary: bool, data: Option<&[u8]>) -> Result<Self, Failure> {
                if binary {
                    value(type_oid, data, &[$($oid),+], $binary)
                } else {
                    value(type_oid, data, &[$($oid),+], $text)
                }
            }
        }

        impl Decode for $type {}
    };
}

decode!(
    bool,
    "bool",
    [oid::BOOL],
    text: |value: &[u8]| match value {
        b"t" => Some(true),
        b"f" => Some(false),
        _ => None,
    },
    binary: |value: &[u8]| match value {
        [1] => Some(true),
        [0] => Some(false),
        _ => None,
    }
);
decode!(i16, "i16", [oid::INT2], text: parsed, binary: be(i16::from_be_bytes));
decode!(i32, "i32", [oid::INT4], text: parsed, binary: be(i32::from_be_bytes));
decode!(i64, "i64", [oid::INT8], text: parsed, binary: be(i64::from_be_bytes));
decode!(f32, "f32", [oid::FLOAT4], text: parsed, binary: be(f32::from_be_bytes));
decode!(f64, "f64", [oid::FLOAT8], text: parsed, binary: be(f64::from_be_bytes));
decode!(
    String,
    "String",
    [oid::TEXT, oid::VARCHAR, oid::BPCHAR, oid::NAME],
    text: utf8,
    binary: utf8
);
decode!(
    Vec<u8>,
    "Vec<u8>",
    [oid::BYTEA],
    text: bytea,
    binary: |value: &[u8]| Some(value.to_vec())
);

/// The `bytea` hex output format, PostgreSQL's default `bytea_output`.
fn bytea(value: &[u8]) -> Option<Vec<u8>> {
    let digits = value.strip_prefix(b"\\x")?;
    if !digits.len().is_multiple_of(2) {
        return None;
    }
    digits
        .chunks(2)
        .map(|pair| {
            let high = char::from(pair[0]).to_digit(16)?;
            let low = char::from(pair[1]).to_digit(16)?;
            u8::try_from(high * 16 + low).ok()
        })
        .collect()
}

impl<T: Decode> sealed::Decode for Option<T> {
    const RUST_TYPE: &'static str = T::RUST_TYPE;

    fn decode(type_oid: u32, binary: bool, value: Option<&[u8]>) -> Result<Self, Failure> {
        match value {
            None => match T::decode(type_oid, binary, None) {
                Err(Failure::TypeMismatch) => Err(Failure::TypeMismatch),
                _ => Ok(None),
            },
            Some(value) => T::decode(type_oid, binary, Some(value)).map(Some),
        }
    }
}

impl<T: Decode> Decode for Option<T> {}

#[cfg(test)]
mod tests {
    use super::sealed::Decode as _;
    use super::*;

    fn ok<T: Decode + PartialEq + std::fmt::Debug>(type_oid: u32, value: &[u8], expected: T) {
        assert_eq!(T::decode(type_oid, false, Some(value)).ok(), Some(expected));
    }

    #[test]
    fn decodes_each_supported_type() {
        ok(oid::BOOL, b"t", true);
        ok(oid::BOOL, b"f", false);
        ok(oid::INT2, b"-32768", i16::MIN);
        ok(oid::INT4, b"2147483647", i32::MAX);
        ok(oid::INT8, b"-9223372036854775808", i64::MIN);
        ok(oid::FLOAT4, b"1.5", 1.5_f32);
        ok(oid::FLOAT8, b"-Infinity", f64::NEG_INFINITY);
        ok(oid::TEXT, "olá".as_bytes(), "olá".to_owned());
        ok(oid::VARCHAR, b"x", "x".to_owned());
        ok(oid::BPCHAR, b"x  ", "x  ".to_owned());
        ok(oid::NAME, b"users", "users".to_owned());
        ok(oid::BYTEA, b"\\x00abFF", vec![0x00_u8, 0xab, 0xff]);
        ok(oid::INT4, b"7", Some(7_i32));
    }

    #[test]
    fn float_nan_decodes() {
        assert!(matches!(
            f64::decode(oid::FLOAT8, false, Some(b"NaN")),
            Ok(value) if value.is_nan()
        ));
    }

    #[test]
    fn null_decodes_only_into_option() {
        assert!(matches!(
            i32::decode(oid::INT4, false, None),
            Err(Failure::UnexpectedNull)
        ));
        assert!(matches!(
            Option::<i32>::decode(oid::INT4, false, None),
            Ok(None)
        ));
    }

    #[test]
    fn types_do_not_convert_implicitly() {
        assert!(matches!(
            i64::decode(oid::INT4, false, Some(b"1")),
            Err(Failure::TypeMismatch)
        ));
        assert!(matches!(
            String::decode(oid::INT4, false, Some(b"1")),
            Err(Failure::TypeMismatch)
        ));
        assert!(matches!(
            Option::<i64>::decode(oid::INT4, false, None),
            Err(Failure::TypeMismatch)
        ));
    }

    #[test]
    fn invalid_text_is_rejected() {
        assert!(matches!(
            bool::decode(oid::BOOL, false, Some(b"yes")),
            Err(Failure::InvalidValue)
        ));
        assert!(matches!(
            i16::decode(oid::INT2, false, Some(b"70000")),
            Err(Failure::InvalidValue)
        ));
        assert!(matches!(
            Vec::<u8>::decode(oid::BYTEA, false, Some(b"\\x0")),
            Err(Failure::InvalidValue)
        ));
        assert!(matches!(
            Vec::<u8>::decode(oid::BYTEA, false, Some(b"\\000")),
            Err(Failure::InvalidValue)
        ));
        assert!(matches!(
            String::decode(oid::TEXT, false, Some(b"\xff")),
            Err(Failure::InvalidValue)
        ));
    }

    fn binary<T: Decode + PartialEq + std::fmt::Debug>(type_oid: u32, value: &[u8], expected: T) {
        assert_eq!(T::decode(type_oid, true, Some(value)).ok(), Some(expected));
    }

    #[test]
    fn decodes_each_supported_type_in_binary() {
        binary(oid::BOOL, &[1], true);
        binary(oid::BOOL, &[0], false);
        binary(oid::INT2, &[0x80, 0], i16::MIN);
        binary(oid::INT4, &[0x7f, 0xff, 0xff, 0xff], i32::MAX);
        binary(oid::INT8, &(-2_i64).to_be_bytes(), -2_i64);
        binary(oid::FLOAT4, &1.5_f32.to_be_bytes(), 1.5_f32);
        binary(oid::FLOAT8, &0.1_f64.to_be_bytes(), 0.1_f64);
        binary(oid::TEXT, "olá".as_bytes(), "olá".to_owned());
        binary(oid::BYTEA, &[0, 0xab, 0xff], vec![0x00_u8, 0xab, 0xff]);
        binary(oid::INT4, &[0, 0, 0, 7], Some(7_i32));
    }

    #[test]
    fn binary_values_of_the_wrong_size_are_invalid() {
        assert!(matches!(
            i32::decode(oid::INT4, true, Some(&[0, 1])),
            Err(Failure::InvalidValue)
        ));
        assert!(matches!(
            bool::decode(oid::BOOL, true, Some(&[2])),
            Err(Failure::InvalidValue)
        ));
    }
}
