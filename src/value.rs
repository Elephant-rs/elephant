use std::fmt;

use crate::types::Interval;

/// A value which can be sent as a PostgreSQL parameter.
///
/// This is a semantic value representation, not PostgreSQL wire encoding.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum Value {
    Null,
    Bool(bool),
    /// `smallint`
    Int2(i16),
    /// `integer`
    Int4(i32),
    /// `bigint`
    Int8(i64),
    /// `real`
    Float4(f32),
    /// `double precision`
    Float8(f64),
    /// Text whose PostgreSQL type the server infers from the statement, so
    /// it can also fill columns Elephant has no Rust type for yet.
    Text(String),
    Bytes(Vec<u8>),
    /// `uuid`, as its 16 bytes.
    Uuid([u8; 16]),
    /// `date`, as days since 2000-01-01.
    Date(i32),
    /// `time`, as microseconds since midnight.
    Time(i64),
    /// `timestamp` (without time zone), as microseconds since
    /// 2000-01-01 00:00:00.
    Timestamp(i64),
    /// `timestamptz`, as microseconds since 2000-01-01 00:00:00 UTC.
    TimestampTz(i64),
    Interval(Interval),
    /// `numeric`, as its decimal text, such as `-12.50`.
    Numeric(String),
    /// `jsonb`, as JSON text.
    Json(String),
    /// A one-dimensional array.
    Array(Array),
}

/// A one-dimensional PostgreSQL array: its element type and its elements,
/// any of which may be [`Value::Null`].
#[derive(Clone, Debug, PartialEq)]
pub struct Array {
    element_type: u32,
    elements: Vec<Value>,
}

impl Array {
    pub(crate) fn new(element_type: u32, elements: Vec<Value>) -> Self {
        Self {
            element_type,
            elements,
        }
    }

    pub(crate) fn element_type(&self) -> u32 {
        self.element_type
    }

    pub fn elements(&self) -> &[Value] {
        &self.elements
    }
}

impl fmt::Display for Value {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Null => formatter.write_str("NULL"),
            Self::Bool(value) => value.fmt(formatter),
            Self::Int2(value) => value.fmt(formatter),
            Self::Int4(value) => value.fmt(formatter),
            Self::Int8(value) => value.fmt(formatter),
            Self::Float4(value) => value.fmt(formatter),
            Self::Float8(value) => value.fmt(formatter),
            Self::Text(value) => value.fmt(formatter),
            Self::Bytes(value) => write!(formatter, "<{} bytes>", value.len()),
            Self::Uuid(bytes) => {
                for (index, byte) in bytes.iter().enumerate() {
                    if matches!(index, 4 | 6 | 8 | 10) {
                        formatter.write_str("-")?;
                    }
                    write!(formatter, "{byte:02x}")?;
                }
                Ok(())
            }
            Self::Date(days) => write!(formatter, "date({days} days since 2000-01-01)"),
            Self::Time(microseconds) => write!(formatter, "time({microseconds} µs)"),
            Self::Timestamp(microseconds) => write!(formatter, "timestamp({microseconds} µs)"),
            Self::TimestampTz(microseconds) => {
                write!(formatter, "timestamptz({microseconds} µs)")
            }
            Self::Interval(interval) => write!(
                formatter,
                "interval({} months {} days {} µs)",
                interval.months, interval.days, interval.microseconds
            ),
            Self::Numeric(text) | Self::Json(text) => formatter.write_str(text),
            Self::Array(array) => {
                formatter.write_str("{")?;
                for (index, element) in array.elements.iter().enumerate() {
                    if index > 0 {
                        formatter.write_str(",")?;
                    }
                    element.fmt(formatter)?;
                }
                formatter.write_str("}")
            }
        }
    }
}

/// Converts a Rust value into the value accepted by a typed column.
pub(crate) mod sealed {
    pub trait Sealed {}
}

pub trait ColumnValue<T>: sealed::Sealed {
    fn into_value(self) -> Value;
}

impl sealed::Sealed for bool {}

impl ColumnValue<bool> for bool {
    fn into_value(self) -> Value {
        Value::Bool(self)
    }
}

macro_rules! numeric_value {
    ($($type:ty => $variant:ident),+ $(,)?) => {
        $(
            impl sealed::Sealed for $type {}

            impl ColumnValue<$type> for $type {
                fn into_value(self) -> Value {
                    Value::$variant(self)
                }
            }
        )+
    };
}

numeric_value!(i16 => Int2, i32 => Int4, i64 => Int8, f32 => Float4, f64 => Float8);

impl sealed::Sealed for String {}

impl ColumnValue<String> for String {
    fn into_value(self) -> Value {
        Value::Text(self)
    }
}

impl sealed::Sealed for &str {}

impl ColumnValue<String> for &str {
    fn into_value(self) -> Value {
        Value::Text(self.to_owned())
    }
}

impl sealed::Sealed for Vec<u8> {}

impl ColumnValue<Vec<u8>> for Vec<u8> {
    fn into_value(self) -> Value {
        Value::Bytes(self)
    }
}

impl sealed::Sealed for &[u8] {}

impl ColumnValue<Vec<u8>> for &[u8] {
    fn into_value(self) -> Value {
        Value::Bytes(self.to_vec())
    }
}

/// A value of `T` is also a value of a nullable `T` column. `None` is not:
/// comparisons with NULL are never true in SQL, so NULL is only written by
/// assignments and tested with `is_null`.
macro_rules! nullable_value {
    ($($type:ty => $target:ty),+ $(,)?) => {
        $(
            impl ColumnValue<Option<$target>> for $type {
                fn into_value(self) -> Value {
                    <Self as ColumnValue<$target>>::into_value(self)
                }
            }
        )+
    };
}

nullable_value!(
    bool => bool,
    i16 => i16,
    i32 => i32,
    i64 => i64,
    f32 => f32,
    f64 => f64,
    String => String,
    &str => String,
    Vec<u8> => Vec<u8>,
    &[u8] => Vec<u8>,
);

macro_rules! value_from {
    ($($type:ty => $variant:ident),+ $(,)?) => {
        $(
            impl From<$type> for Value {
                fn from(value: $type) -> Self {
                    Self::$variant(value.into())
                }
            }
        )+
    };
}

value_from!(
    bool => Bool,
    i8 => Int2,
    i16 => Int2,
    i32 => Int4,
    i64 => Int8,
    f32 => Float4,
    f64 => Float8,
    String => Text,
    &str => Text,
    Vec<u8> => Bytes,
    &[u8] => Bytes,
);

impl<T: Into<Value>> From<Option<T>> for Value {
    fn from(value: Option<T>) -> Self {
        value.map_or(Self::Null, Into::into)
    }
}
