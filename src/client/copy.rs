//! The data phase of `COPY FROM STDIN` and `COPY TO STDOUT`.
//!
//! Data is streamed: each call sends or receives one piece, so a copy of any
//! size runs in bounded memory.

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

use crate::error::Error;

use super::connection::CopyOutput;
use super::{Connection, ConnectionError};

/// The largest `CopyData` message Elephant sends, so that one call with a
/// large slice does not build a message of the same size.
const CHUNK: usize = 64 * 1024;

/// A `COPY ... FROM STDIN` in progress, started by
/// [`Connection::copy_in`]. Send the data with `send` or `send_from`, then
/// call `finish`.
///
/// Dropped without `finish`, the copy is aborted on the connection's next
/// use: nothing it sent is kept.
#[must_use = "a copy that is not finished is aborted"]
pub struct CopyIn<'c> {
    connection: &'c mut Connection,
}

impl<'c> CopyIn<'c> {
    pub(crate) fn new(connection: &'c mut Connection) -> Self {
        Self { connection }
    }

    /// Sends data in the copy's format (text or CSV lines). Rows may be split
    /// across calls.
    pub async fn send(&mut self, data: &[u8]) -> Result<(), Error> {
        for chunk in data.chunks(CHUNK) {
            self.connection.send_copy_data(chunk).await?;
        }
        Ok(())
    }

    /// Streams everything `reader` produces, returning the number of bytes
    /// sent.
    pub async fn send_from<R: AsyncRead + Unpin>(&mut self, mut reader: R) -> Result<u64, Error> {
        let mut buffer = vec![0; CHUNK];
        let mut total = 0;
        loop {
            let read = reader
                .read(&mut buffer)
                .await
                .map_err(ConnectionError::Io)?;
            if read == 0 {
                return Ok(total);
            }
            self.connection.send_copy_data(&buffer[..read]).await?;
            total += read as u64;
        }
    }

    /// Ends the data and waits for the server, returning the number of rows
    /// copied. Invalid data is reported here, as a
    /// [`DatabaseError`](crate::DatabaseError), and nothing is kept.
    pub async fn finish(self) -> Result<u64, Error> {
        self.connection.finish_copy_in().await
    }

    /// Aborts the copy: the server discards everything sent.
    pub async fn abort(self, reason: &str) -> Result<(), Error> {
        self.connection.abort_copy_in(reason).await
    }
}

/// A `COPY ... TO STDOUT` in progress, started by
/// [`Connection::copy_out`]. Read the data with `next_chunk` until it
/// returns `None`, or with `write_to`.
///
/// Dropped early, the rest of the data is discarded on the connection's next
/// use.
pub struct CopyOut<'c> {
    connection: &'c mut Connection,
    rows: Option<u64>,
}

impl<'c> CopyOut<'c> {
    pub(crate) fn new(connection: &'c mut Connection) -> Self {
        Self {
            connection,
            rows: None,
        }
    }

    /// The next piece of data, usually one row, or `None` once the copy is
    /// complete.
    pub async fn next_chunk(&mut self) -> Result<Option<Vec<u8>>, Error> {
        if self.rows.is_some() {
            return Ok(None);
        }
        match self.connection.receive_copy_data().await? {
            CopyOutput::Data(chunk) => Ok(Some(chunk)),
            CopyOutput::Done(rows) => {
                self.rows = Some(rows);
                Ok(None)
            }
        }
    }

    /// Writes all remaining data to `writer`, returning the number of rows
    /// copied.
    pub async fn write_to<W: AsyncWrite + Unpin>(mut self, mut writer: W) -> Result<u64, Error> {
        while let Some(chunk) = self.next_chunk().await? {
            writer
                .write_all(&chunk)
                .await
                .map_err(ConnectionError::Io)?;
        }
        writer.flush().await.map_err(ConnectionError::Io)?;
        Ok(self.rows.unwrap_or(0))
    }

    /// The number of rows copied, once `next_chunk` has returned `None`.
    pub fn rows(&self) -> Option<u64> {
        self.rows
    }
}
