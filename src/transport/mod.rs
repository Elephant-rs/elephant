//! Byte transport to the PostgreSQL server, over TCP or TLS. It knows
//! nothing about SQL or protocol messages.

#[cfg(feature = "tls")]
mod tls;

use std::io;
use std::task::{Context, Waker};

use tokio::io::{AsyncReadExt, AsyncWriteExt, ReadBuf};
use tokio::net::TcpStream;

#[cfg(feature = "tls")]
pub(crate) use tls::{TlsError, TlsSettings, Verification};

const READ_CHUNK: usize = 8 * 1024;

/// Reads are buffered by the transport itself so that they are cancel-safe:
/// a read either completes and appends its bytes, or is dropped having
/// appended nothing. Writes are not buffered, because callers assemble each
/// request in full before sending it.
pub(crate) struct Transport {
    stream: Stream,
    received: Vec<u8>,
    /// Bytes of `received` already consumed.
    consumed: usize,
}

enum Stream {
    Tcp(TcpStream),
    #[cfg(feature = "tls")]
    Tls(Box<tokio_rustls::client::TlsStream<TcpStream>>),
}

impl Stream {
    /// The TCP socket, under TLS when there is TLS.
    fn socket(&self) -> &TcpStream {
        match self {
            Self::Tcp(stream) => stream,
            #[cfg(feature = "tls")]
            Self::Tls(stream) => stream.get_ref().0,
        }
    }
}

impl Transport {
    pub(crate) async fn connect(host: &str, port: u16) -> io::Result<Self> {
        let stream = TcpStream::connect((host, port)).await?;
        // Requests are written in full and flushed explicitly, so Nagle's
        // algorithm would only add latency.
        stream.set_nodelay(true)?;
        Ok(Self {
            stream: Stream::Tcp(stream),
            received: Vec::new(),
            consumed: 0,
        })
    }

    #[cfg(feature = "tls")]
    /// Reads one byte straight from the socket, bypassing the buffer. Used
    /// for the single-byte answer to a TLS request: anything the server
    /// sends after it must reach the TLS handshake, not a plaintext buffer.
    pub(crate) async fn read_unbuffered_byte(&mut self) -> io::Result<u8> {
        match &mut self.stream {
            Stream::Tcp(stream) => stream.read_u8().await,
            #[cfg(feature = "tls")]
            Stream::Tls(_) => Err(io::Error::other("TLS is already established")),
        }
    }

    /// Starts TLS on a plain connection.
    #[cfg(feature = "tls")]
    pub(crate) async fn upgrade(
        self,
        host: &str,
        settings: &TlsSettings,
    ) -> Result<Self, TlsError> {
        let Stream::Tcp(stream) = self.stream else {
            return Err(TlsError::Io(io::Error::other("TLS is already established")));
        };
        if self.received.len() > self.consumed {
            // A server, or someone in between, sent bytes before the
            // handshake. Accepting them would let them pose as encrypted.
            return Err(TlsError::Io(io::Error::other(
                "unexpected plaintext data before the TLS handshake",
            )));
        }
        let stream = tls::handshake(stream, host, settings).await?;
        Ok(Self {
            stream: Stream::Tls(Box::new(stream)),
            received: Vec::new(),
            consumed: 0,
        })
    }

    pub(crate) fn is_tls(&self) -> bool {
        match self.stream {
            Stream::Tcp(_) => false,
            #[cfg(feature = "tls")]
            Stream::Tls(_) => true,
        }
    }

    /// The server's end-entity certificate, in DER, when TLS is in use.
    #[cfg(feature = "tls")]
    pub(crate) fn server_certificate(&self) -> Option<&[u8]> {
        match &self.stream {
            Stream::Tcp(_) => None,
            Stream::Tls(stream) => stream
                .get_ref()
                .1
                .peer_certificates()
                .and_then(|certificates| certificates.first())
                .map(|certificate| certificate.as_ref()),
        }
    }

    pub(crate) async fn send(&mut self, bytes: &[u8]) -> io::Result<()> {
        match &mut self.stream {
            Stream::Tcp(stream) => stream.write_all(bytes).await,
            #[cfg(feature = "tls")]
            Stream::Tls(stream) => {
                stream.write_all(bytes).await?;
                // rustls holds encrypted records until flushed.
                stream.flush().await
            }
        }
    }

    /// The bytes received and not yet consumed.
    pub(crate) fn buffered(&self) -> &[u8] {
        &self.received[self.consumed..]
    }

    pub(crate) fn consume(&mut self, count: usize) {
        self.consumed = (self.consumed + count).min(self.received.len());
        if self.consumed == self.received.len() {
            self.received.clear();
            self.consumed = 0;
        }
    }

    /// Waits for more bytes and appends them to the buffer. Cancel-safe.
    pub(crate) async fn fill(&mut self) -> io::Result<()> {
        let mut chunk = [0; READ_CHUNK];
        let count = match &mut self.stream {
            Stream::Tcp(stream) => stream.read(&mut chunk).await?,
            #[cfg(feature = "tls")]
            Stream::Tls(stream) => stream.read(&mut chunk).await?,
        };
        if count == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        if self.consumed > 0 {
            self.received.drain(..self.consumed);
            self.consumed = 0;
        }
        self.received.extend_from_slice(&chunk[..count]);
        Ok(())
    }

    /// Waits until the peer closes the connection, discarding what it sends.
    pub(crate) async fn wait_for_close(&mut self) -> io::Result<()> {
        loop {
            match self.fill().await {
                Ok(()) => self.consume(usize::MAX),
                Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => return Ok(()),
                Err(error) => return Err(error),
            }
        }
    }

    /// Whether the server closed the socket or sent unsolicited bytes while
    /// the session was idle, such as the FATAL message PostgreSQL sends
    /// before terminating a backend. Checked without blocking.
    pub(crate) fn closed_or_unsolicited(&self) -> bool {
        if !self.buffered().is_empty() {
            return true;
        }
        let socket = self.stream.socket();
        let mut byte = [0; 1];
        let mut buffer = ReadBuf::new(&mut byte);
        let mut context = Context::from_waker(Waker::noop());
        socket.poll_peek(&mut context, &mut buffer).is_ready()
    }

    pub(crate) async fn shutdown(&mut self) -> io::Result<()> {
        match &mut self.stream {
            Stream::Tcp(stream) => stream.shutdown().await,
            #[cfg(feature = "tls")]
            Stream::Tls(stream) => stream.shutdown().await,
        }
    }
}
