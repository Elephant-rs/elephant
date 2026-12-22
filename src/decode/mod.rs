//! Conversion of PostgreSQL result values into Rust values. The decoder does
//! not know how the query that produced the rows was built.

mod error;
mod row;
pub(crate) mod value;

pub use error::DecodeError;
pub(crate) use row::RowColumn;
pub use row::{Row, RowIndex};
pub use value::Decode;
