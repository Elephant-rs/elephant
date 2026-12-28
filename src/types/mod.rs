//! PostgreSQL types beyond the built-in scalars: arrays, `interval`, and the
//! optional integrations with external crates, each behind a feature named
//! after its crate. Each file maps one family of types in both directions:
//! Rust value to [`Value`](crate::Value) parameter, PostgreSQL result to
//! Rust value, and schema metadata.

/// Implements everything a scalar column type needs: conversion into a
/// parameter (also for nullable columns), schema metadata, binary decoding
/// and use as an array element.
///
/// `decode` parses the binary value; `decode_by_type` also receives the
/// type OID, for a Rust type read from more than one PostgreSQL type whose
/// binary formats differ.
macro_rules! scalar_type {
    (
        $type:ty, $name:literal, $sql:expr,
        element: $element:expr, arrays: [$($array:expr),+],
        value: $value:expr,
        decode: [$($oid:expr),+] => $decode:expr $(,)?
    ) => {
        scalar_type!(
            $type, $name, $sql,
            element: $element, arrays: [$($array),+],
            value: $value,
            decode_by_type: [$($oid),+] => |_, bytes| {
                let decode: fn(&[u8]) -> Option<$type> = $decode;
                decode(bytes)
            },
        );
    };
    (
        $type:ty, $name:literal, $sql:expr,
        element: $element:expr, arrays: [$($array:expr),+],
        value: $value:expr,
        decode_by_type: [$($oid:expr),+] => $decode:expr $(,)?
    ) => {
        impl crate::value::sealed::Sealed for $type {}

        impl crate::value::ColumnValue<$type> for $type {
            fn into_value(self) -> crate::Value {
                let convert: fn($type) -> crate::Value = $value;
                convert(self)
            }
        }

        impl crate::value::ColumnValue<Option<$type>> for $type {
            fn into_value(self) -> crate::Value {
                <Self as crate::value::ColumnValue<$type>>::into_value(self)
            }
        }

        impl From<$type> for crate::Value {
            fn from(value: $type) -> Self {
                <$type as crate::value::ColumnValue<$type>>::into_value(value)
            }
        }

        impl crate::schema::sql_type::sealed::PostgresType for $type {}

        impl crate::schema::PostgresType for $type {
            const SQL_TYPE: crate::schema::SqlType = $sql;
            const NULLABLE: bool = false;
            type Nullable = Option<Self>;
        }

        impl crate::decode::value::sealed::Decode for $type {
            const RUST_TYPE: &'static str = $name;

            fn decode(
                type_oid: u32,
                binary: bool,
                value: Option<&[u8]>,
            ) -> Result<Self, crate::decode::value::Failure> {
                let decode: fn(u32, &[u8]) -> Option<$type> = $decode;
                crate::decode::value::binary_value(type_oid, binary, value, &[$($oid),+], |bytes| {
                    decode(type_oid, bytes)
                })
            }
        }

        impl crate::decode::Decode for $type {}

        impl crate::types::array::sealed::ArrayElement for $type {}

        impl crate::types::ArrayElement for $type {
            const ELEMENT_TYPE: u32 = $element;
            const ARRAY_TYPES: &'static [u32] = &[$($array),+];

            fn into_element(self) -> crate::Value {
                <Self as crate::value::ColumnValue<$type>>::into_value(self)
            }
        }
    };
}

pub(crate) mod array;
#[cfg(feature = "chrono")]
mod chrono;
#[cfg(feature = "rust_decimal")]
mod decimal;
mod interval;
#[cfg(feature = "serde_json")]
mod json;
#[cfg(feature = "uuid")]
mod uuid;

pub use array::ArrayElement;
pub use interval::Interval;
#[cfg(feature = "serde_json")]
pub use json::Json;
