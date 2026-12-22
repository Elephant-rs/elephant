use std::error::Error;
use std::fmt;

/// A result value that cannot be converted into the requested Rust type.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum DecodeError {
    /// The row has a different number of columns than the Rust type expects.
    ColumnCount {
        expected: usize,
        actual: usize,
    },
    ColumnIndexOutOfRange {
        index: usize,
        columns: usize,
    },
    ColumnNotFound {
        name: String,
    },
    /// The value is NULL and the Rust type cannot represent NULL; use `Option<T>`.
    UnexpectedNull {
        column: String,
        rust_type: &'static str,
    },
    /// The PostgreSQL type of the column does not decode into the Rust type.
    TypeMismatch {
        column: String,
        rust_type: &'static str,
        type_oid: u32,
    },
    /// The value's text could not be parsed as the Rust type.
    InvalidValue {
        column: String,
        rust_type: &'static str,
    },
}

impl fmt::Display for DecodeError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ColumnCount { expected, actual } => write!(
                formatter,
                "expected {expected} columns, but the row has {actual}"
            ),
            Self::ColumnIndexOutOfRange { index, columns } => {
                write!(
                    formatter,
                    "column index {index} is out of range for {columns} columns"
                )
            }
            Self::ColumnNotFound { name } => write!(formatter, "no column named `{name}`"),
            Self::UnexpectedNull { column, rust_type } => write!(
                formatter,
                "column `{column}` is NULL, which `{rust_type}` cannot hold; use Option"
            ),
            Self::TypeMismatch {
                column,
                rust_type,
                type_oid,
            } => write!(
                formatter,
                "column `{column}` has PostgreSQL type OID {type_oid}, which does not decode into `{rust_type}`"
            ),
            Self::InvalidValue { column, rust_type } => {
                write!(
                    formatter,
                    "column `{column}` holds an invalid `{rust_type}` value"
                )
            }
        }
    }
}

impl Error for DecodeError {}
