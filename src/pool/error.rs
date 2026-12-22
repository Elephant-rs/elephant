use std::error::Error;
use std::fmt;
use std::time::Duration;

/// A connection could not be obtained from the pool.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum PoolError {
    /// Every connection stayed in use for the whole acquire timeout.
    AcquireTimeout {
        timeout: Duration,
    },
    /// The pool was closed.
    Closed,
    InvalidOptions {
        reason: &'static str,
    },
}

impl fmt::Display for PoolError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::AcquireTimeout { timeout } => write!(
                formatter,
                "no connection became available within {timeout:?}"
            ),
            Self::Closed => formatter.write_str("the connection pool is closed"),
            Self::InvalidOptions { reason } => {
                write!(formatter, "invalid pool options: {reason}")
            }
        }
    }
}

impl Error for PoolError {}
