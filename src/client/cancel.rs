use std::fmt;
use std::sync::Arc;

use crate::error::Error;
use crate::protocol;

use super::{ConnectOptions, ConnectionError, SslMode, establish};

/// Asks the server to cancel whatever statement a connection is running.
///
/// Obtained with [`Connection::cancel_token`](super::Connection::cancel_token)
/// before running the statement, and usable from another task while the
/// connection is busy. Cancellation is a request: the statement may finish
/// before the server acts on it. A cancelled statement fails with SQLSTATE
/// `57014` (`query_canceled`), and the connection stays usable.
#[derive(Clone)]
pub struct CancelToken {
    options: Arc<ConnectOptions>,
    tls: bool,
    process_id: i32,
    secret_key: Vec<u8>,
}

impl CancelToken {
    pub(crate) fn new(
        options: Arc<ConnectOptions>,
        tls: bool,
        process_id: i32,
        secret_key: Vec<u8>,
    ) -> Self {
        Self {
            options,
            tls,
            process_id,
            secret_key,
        }
    }

    /// Sends the cancel request on a new connection, encrypted when the
    /// cancelled connection is.
    ///
    /// Returns once the server has received the request and closed that
    /// connection. By then the cancel signal has been delivered, so it
    /// cannot reach a statement sent afterwards.
    pub async fn cancel(&self) -> Result<(), Error> {
        let mode = if self.tls {
            self.options.ssl_mode_value()
        } else {
            SslMode::Disable
        };
        let mut transport = establish::open(&self.options, mode).await?;
        let mut request = Vec::new();
        protocol::cancel_request(&mut request, self.process_id, &self.secret_key)?;
        transport
            .send(&request)
            .await
            .map_err(ConnectionError::Io)?;
        transport
            .wait_for_close()
            .await
            .map_err(ConnectionError::Io)?;
        Ok(())
    }
}

impl fmt::Debug for CancelToken {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CancelToken")
            .field("process_id", &self.process_id)
            .field("tls", &self.tls)
            .finish_non_exhaustive()
    }
}
