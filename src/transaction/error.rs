use std::error::Error;
use std::fmt;

/// A transaction did not end the way it was asked to.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum TransactionError {
    /// `COMMIT` reached a transaction that an earlier error had aborted, so
    /// PostgreSQL rolled it back instead. Nothing was saved.
    RolledBack,
}

impl fmt::Display for TransactionError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::RolledBack => formatter.write_str(
                "the transaction was aborted by an earlier error and was rolled back instead of committed",
            ),
        }
    }
}

impl Error for TransactionError {}
