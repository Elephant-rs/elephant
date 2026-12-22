use std::error::Error;
use std::fmt;

/// How many rows an operation required.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExpectedRows {
    /// `one`: exactly one row.
    ExactlyOne,
    /// `optional`: zero or one row.
    AtMostOne,
}

/// A query returned a number of rows its operation does not allow.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RowCountError {
    expected: ExpectedRows,
    actual: usize,
}

impl RowCountError {
    pub(crate) fn new(expected: ExpectedRows, actual: usize) -> Self {
        Self { expected, actual }
    }

    pub fn expected(&self) -> ExpectedRows {
        self.expected
    }

    /// The number of rows the query returned.
    pub fn actual(&self) -> usize {
        self.actual
    }
}

impl fmt::Display for RowCountError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let expected = match self.expected {
            ExpectedRows::ExactlyOne => "exactly one row",
            ExpectedRows::AtMostOne => "at most one row",
        };
        write!(
            formatter,
            "expected {expected}, but the query returned {}",
            self.actual
        )
    }
}

impl Error for RowCountError {}
