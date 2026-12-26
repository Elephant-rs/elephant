//! Execution of compiled queries and mapping of their rows into Rust values.
//!
//! The Query Builder does not know about connections: these operations take
//! a query, compile it and hand the resulting `CompiledQuery` to an
//! [`Executor`].

mod error;
mod executor;
mod fetch;
mod from_row;
mod rows_by_key;
mod stream;

pub use error::{ExpectedRows, RowCountError};
pub use executor::Executor;
pub use from_row::{FromProjection, FromRow, Projected};
pub use rows_by_key::RowsByKey;
pub use stream::RowStream;
