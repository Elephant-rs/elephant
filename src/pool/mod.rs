//! The connection pool and the `Database` handle built on it.

mod core;
mod database;
mod error;
mod options;
mod pooled;

pub use database::Database;
pub use error::PoolError;
pub use options::PoolOptions;
pub use pooled::PooledConnection;
