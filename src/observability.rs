//! Optional `tracing` instrumentation at layer boundaries.
//!
//! Each function is one observation point. Without the `tracing` feature
//! they do nothing. Parameter values are never recorded: a query span
//! carries its SQL, which holds placeholders, never the bound values.
//!
//! | Span or event | Level | Fields |
//! |---|---|---|
//! | `elephant.acquire` span | debug | |
//! | `elephant.query` span | debug | `sql` |
//! | `elephant.decode` span | debug | `rows` |
//! | protocol messages | trace | message type, byte count |
//! | server notices | by severity | `severity`, `code`, `message` |

use std::future::Future;

use crate::protocol::ErrorFields;

/// Acquiring a connection from the pool.
pub(crate) async fn acquire<F: Future>(future: F) -> F::Output {
    #[cfg(feature = "tracing")]
    {
        use tracing::Instrument;
        future
            .instrument(tracing::debug_span!("elephant.acquire"))
            .await
    }
    #[cfg(not(feature = "tracing"))]
    {
        future.await
    }
}

/// Running one statement, identified by its SQL.
pub(crate) async fn query<F: Future>(sql: &str, future: F) -> F::Output {
    #[cfg(feature = "tracing")]
    {
        use tracing::Instrument;
        future
            .instrument(tracing::debug_span!("elephant.query", sql))
            .await
    }
    #[cfg(not(feature = "tracing"))]
    {
        let _ = sql;
        future.await
    }
}

/// Decoding result rows into Rust values.
pub(crate) fn decode<T>(rows: usize, decode: impl FnOnce() -> T) -> T {
    #[cfg(feature = "tracing")]
    {
        tracing::debug_span!("elephant.decode", rows).in_scope(decode)
    }
    #[cfg(not(feature = "tracing"))]
    {
        let _ = rows;
        decode()
    }
}

/// A request written to the server.
pub(crate) fn sent(bytes: usize) {
    #[cfg(feature = "tracing")]
    tracing::trace!(bytes, "elephant.protocol.send");
    #[cfg(not(feature = "tracing"))]
    let _ = bytes;
}

/// A message read from the server, by its type byte.
pub(crate) fn received(message: u8, bytes: usize) {
    #[cfg(feature = "tracing")]
    tracing::trace!(
        message = %char::from(message),
        bytes,
        "elephant.protocol.receive"
    );
    #[cfg(not(feature = "tracing"))]
    let _ = (message, bytes);
}

/// A `NoticeResponse`. Notices never interrupt execution; with the
/// `tracing` feature they are reported at a level matching their severity.
pub(crate) fn notice(fields: &ErrorFields) {
    #[cfg(feature = "tracing")]
    {
        let field = |code: u8| {
            fields
                .0
                .iter()
                .find(|(field, _)| *field == code)
                .map_or("", |(_, value)| value.as_str())
        };
        let severity = match field(b'V') {
            "" => field(b'S'),
            severity => severity,
        };
        let code = field(b'C');
        let message = field(b'M');
        match severity {
            "WARNING" => tracing::warn!(severity, code, message, "elephant.notice"),
            "DEBUG" => tracing::debug!(severity, code, message, "elephant.notice"),
            _ => tracing::info!(severity, code, message, "elephant.notice"),
        }
    }
    #[cfg(not(feature = "tracing"))]
    let _ = fields;
}
