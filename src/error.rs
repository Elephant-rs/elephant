use std::error::Error as StdError;
use std::fmt;

use crate::client::{ConnectionError, DatabaseError};
use crate::decode::DecodeError;
use crate::execution::RowCountError;
use crate::pool::PoolError;
use crate::postgres::CompileError;
use crate::protocol::ProtocolError;
use crate::transaction::TransactionError;

/// Any Elephant failure, keeping the error of the layer that owns it.
#[derive(Debug)]
#[non_exhaustive]
pub enum Error {
    Compile(CompileError),
    Connection(ConnectionError),
    Protocol(ProtocolError),
    Database(DatabaseError),
    Decode(DecodeError),
    Pool(PoolError),
    RowCount(RowCountError),
    Transaction(TransactionError),
}

impl Error {
    /// The server error, when the failure came from PostgreSQL.
    pub fn as_database_error(&self) -> Option<&DatabaseError> {
        match self {
            Self::Database(error) => Some(error),
            _ => None,
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Compile(error) => error.fmt(formatter),
            Self::Connection(error) => error.fmt(formatter),
            Self::Protocol(error) => write!(formatter, "protocol error: {error}"),
            Self::Database(error) => error.fmt(formatter),
            Self::Decode(error) => error.fmt(formatter),
            Self::Pool(error) => error.fmt(formatter),
            Self::RowCount(error) => error.fmt(formatter),
            Self::Transaction(error) => error.fmt(formatter),
        }
    }
}

impl StdError for Error {
    fn source(&self) -> Option<&(dyn StdError + 'static)> {
        Some(match self {
            Self::Compile(error) => error,
            Self::Connection(error) => error,
            Self::Protocol(error) => error,
            Self::Database(error) => error,
            Self::Decode(error) => error,
            Self::Pool(error) => error,
            Self::RowCount(error) => error,
            Self::Transaction(error) => error,
        })
    }
}

macro_rules! from_layer {
    ($($variant:ident($type:ty)),+ $(,)?) => {
        $(
            impl From<$type> for Error {
                fn from(error: $type) -> Self {
                    Self::$variant(error)
                }
            }
        )+
    };
}

from_layer!(
    Compile(CompileError),
    Connection(ConnectionError),
    Protocol(ProtocolError),
    Database(DatabaseError),
    Decode(DecodeError),
    Pool(PoolError),
    RowCount(RowCountError),
    Transaction(TransactionError),
);
