//! PostgreSQL frontend/backend protocol, version 3.0.
//!
//! Encoding and decoding are pure functions over bytes. This layer knows
//! nothing about queries, schemas or the AST.

mod backend;
mod error;
mod frontend;

pub(crate) use backend::{
    Authentication, BackendMessage, ErrorFields, HEADER_LENGTH, Notification, TransactionStatus,
    decode, header,
};
pub use error::ProtocolError;
#[cfg_attr(not(feature = "tls"), allow(unused_imports))]
pub(crate) use frontend::{
    BindParameter, bind, cancel_request, close_statement, copy_data, copy_done, copy_fail,
    describe_portal, execute, parse, password, query, sasl_initial_response, sasl_response,
    ssl_request, startup, sync, terminate,
};
