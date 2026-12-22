//! Opens the byte stream to the server: TCP, then TLS as `sslmode` asks,
//! through PostgreSQL's `SSLRequest` exchange.

use crate::error::Error;
use crate::transport::Transport;

use super::{ConnectOptions, ConnectionError, SslMode};

pub(crate) async fn open(options: &ConnectOptions, mode: SslMode) -> Result<Transport, Error> {
    if mode.requires_tls() && !cfg!(feature = "tls") {
        return Err(ConnectionError::TlsNotSupported {
            sslmode: mode.to_string(),
        }
        .into());
    }
    let transport = Transport::connect(options.host_name(), options.port_number())
        .await
        .map_err(ConnectionError::Io)?;
    #[cfg(feature = "tls")]
    if mode != SslMode::Disable {
        return negotiate_tls(transport, options, mode).await;
    }
    Ok(transport)
}

#[cfg(feature = "tls")]
async fn negotiate_tls(
    mut transport: Transport,
    options: &ConnectOptions,
    mode: SslMode,
) -> Result<Transport, Error> {
    use crate::protocol::{self, ProtocolError};
    use crate::transport::TlsError;

    let mut request = Vec::new();
    protocol::ssl_request(&mut request)?;
    transport
        .send(&request)
        .await
        .map_err(ConnectionError::Io)?;
    match transport
        .read_unbuffered_byte()
        .await
        .map_err(ConnectionError::Io)?
    {
        b'S' => transport
            .upgrade(options.host_name(), &tls_settings(options, mode))
            .await
            .map_err(|error| match error {
                TlsError::Io(error) => ConnectionError::TlsHandshake(error).into(),
                TlsError::Configuration(reason) => {
                    ConnectionError::TlsConfiguration { reason }.into()
                }
            }),
        b'N' if mode.requires_tls() => Err(ConnectionError::TlsRefused.into()),
        b'N' => Ok(transport),
        // Servers too old to understand the request answer with an error.
        other => Err(ProtocolError::UnexpectedMessage { message: other }.into()),
    }
}

#[cfg(feature = "tls")]
fn tls_settings(options: &ConnectOptions, mode: SslMode) -> crate::transport::TlsSettings {
    use crate::transport::{TlsSettings, Verification};

    let verification = match mode {
        SslMode::VerifyFull => Verification::Full,
        SslMode::VerifyCa => Verification::Chain,
        // As in libpq, `require` with a root certificate verifies the chain.
        SslMode::Require if options.ssl_root_cert_path().is_some() => Verification::Chain,
        SslMode::Disable | SslMode::Prefer | SslMode::Require => Verification::None,
    };
    TlsSettings {
        verification,
        root_cert: options.ssl_root_cert_path().map(Into::into),
        client_cert: options
            .ssl_client_cert_paths()
            .map(|(cert, key)| (cert.into(), key.into())),
    }
}
