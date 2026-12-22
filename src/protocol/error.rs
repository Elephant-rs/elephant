use std::error::Error;
use std::fmt;

/// A message that violates the PostgreSQL protocol, or that cannot be encoded.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ProtocolError {
    /// A message ended before all of its fields were read.
    Truncated { message: u8 },
    /// A message had bytes left over after all of its fields were read.
    TrailingBytes { message: u8 },
    /// A message declared a length that is invalid or larger than the limit.
    InvalidLength { message: u8, length: i64 },
    /// A message type that this client does not know.
    UnknownMessage { message: u8 },
    /// A message that is valid but not expected at this point of the exchange.
    UnexpectedMessage { message: u8 },
    /// A string field was not valid UTF-8.
    InvalidUtf8 { message: u8 },
    /// A field had a value outside its allowed range.
    InvalidField { message: u8, field: &'static str },
    /// A string sent to the server contained a NUL byte, which the protocol cannot carry.
    NulInString,
    /// More parameters than the protocol allows in one statement (65535).
    TooManyParameters { count: usize },
    /// A frontend message would exceed the maximum message length.
    MessageTooLarge,
    /// A parameter value cannot be encoded in PostgreSQL's wire format,
    /// such as a [`Value::Numeric`](crate::Value::Numeric) that is not a
    /// decimal number. `position` counts from 1, as `$1` does.
    InvalidParameter {
        position: usize,
        reason: &'static str,
    },
}

impl fmt::Display for ProtocolError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let tag = |message: &u8| char::from(*message).escape_default().to_string();
        match self {
            Self::Truncated { message } => {
                write!(formatter, "truncated '{}' message", tag(message))
            }
            Self::TrailingBytes { message } => {
                write!(
                    formatter,
                    "unexpected trailing bytes in '{}' message",
                    tag(message)
                )
            }
            Self::InvalidLength { message, length } => {
                write!(
                    formatter,
                    "invalid length {length} for '{}' message",
                    tag(message)
                )
            }
            Self::UnknownMessage { message } => {
                write!(formatter, "unknown backend message '{}'", tag(message))
            }
            Self::UnexpectedMessage { message } => {
                write!(formatter, "unexpected backend message '{}'", tag(message))
            }
            Self::InvalidUtf8 { message } => {
                write!(formatter, "invalid UTF-8 in '{}' message", tag(message))
            }
            Self::InvalidField { message, field } => {
                write!(formatter, "invalid {field} in '{}' message", tag(message))
            }
            Self::NulInString => formatter.write_str("string contains a NUL byte"),
            Self::TooManyParameters { count } => {
                write!(
                    formatter,
                    "{count} parameters exceed the protocol limit of 65535"
                )
            }
            Self::InvalidParameter { position, reason } => {
                write!(
                    formatter,
                    "parameter ${position} cannot be encoded: {reason}"
                )
            }
            Self::MessageTooLarge => formatter.write_str("message exceeds the maximum length"),
        }
    }
}

impl Error for ProtocolError {}
