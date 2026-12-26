//! A PostgreSQL session: configuration, authentication and statement
//! execution. The client receives SQL and parameters; it does not know how
//! they were built.

mod cancel;
mod config;
mod connection;
mod copy;
mod error;
mod establish;
mod md5;
mod notification;
mod parameter;
mod scram;
mod security;
mod statement_cache;
mod text_result;

pub use cancel::CancelToken;
pub use config::ConnectOptions;
pub use connection::Connection;
pub(crate) use connection::StreamedStatement;
pub use copy::{CopyIn, CopyOut};
pub use error::{AuthenticationError, ConnectionError, DatabaseError};
pub use notification::Notification;
pub use security::{ChannelBinding, SslMode};
pub use text_result::TextResult;
