//! TLS over a TCP connection, with rustls and the `ring` provider.

use std::fmt;
use std::io;
use std::path::PathBuf;
use std::sync::Arc;

use rustls::client::WebPkiServerVerifier;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{CryptoProvider, verify_tls12_signature, verify_tls13_signature};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, ServerName, UnixTime};
use rustls::{
    CertificateError, ClientConfig, DigitallySignedStruct, RootCertStore, SignatureScheme,
};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;
use tokio_rustls::client::TlsStream;

/// The ALPN protocol PostgreSQL 17 and later expect from TLS clients.
const ALPN_POSTGRESQL: &[u8] = b"postgresql";

/// How much of the server's certificate to check.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Verification {
    /// Encrypt only. The handshake still proves the server holds the key of
    /// the certificate it presents, but any certificate is accepted.
    None,
    /// The certificate must chain to a trusted authority.
    Chain,
    /// The certificate must chain to a trusted authority and name the host.
    Full,
}

#[derive(Clone, Debug)]
pub(crate) struct TlsSettings {
    pub(crate) verification: Verification,
    /// PEM authorities to trust. Without it, the Mozilla root store is used.
    pub(crate) root_cert: Option<PathBuf>,
    /// PEM client certificate chain and private key.
    pub(crate) client_cert: Option<(PathBuf, PathBuf)>,
}

#[derive(Debug)]
pub(crate) enum TlsError {
    Io(io::Error),
    Configuration(String),
}

pub(crate) async fn handshake(
    stream: TcpStream,
    host: &str,
    settings: &TlsSettings,
) -> Result<TlsStream<TcpStream>, TlsError> {
    let config = client_config(settings)?;
    let server_name = ServerName::try_from(host.to_owned())
        .map_err(|_| TlsError::Configuration(format!("`{host}` is not a valid TLS server name")))?;
    TlsConnector::from(Arc::new(config))
        .connect(server_name, stream)
        .await
        .map_err(TlsError::Io)
}

fn client_config(settings: &TlsSettings) -> Result<ClientConfig, TlsError> {
    // rustls deprecates the ring provider because it lacks post-quantum key
    // exchange. Elephant keeps ring because it builds with only a C
    // compiler; aws-lc-rs would add a large C library to every TLS build.
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let verifier: Arc<dyn ServerCertVerifier> = match settings.verification {
        Verification::None => Arc::new(AcceptAnyCertificate {
            provider: Arc::clone(&provider),
        }),
        Verification::Chain => Arc::new(IgnoreHostName {
            inner: web_pki(settings, &provider)?,
        }),
        Verification::Full => web_pki(settings, &provider)?,
    };
    let builder = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(configuration)?
        .dangerous()
        .with_custom_certificate_verifier(verifier);
    let mut config = match &settings.client_cert {
        None => builder.with_no_client_auth(),
        Some((cert, key)) => {
            let chain = CertificateDer::pem_file_iter(cert)
                .and_then(|certificates| certificates.collect::<Result<Vec<_>, _>>())
                .map_err(|error| {
                    TlsError::Configuration(format!("sslcert {}: {error}", cert.display()))
                })?;
            let key = PrivateKeyDer::from_pem_file(key).map_err(|error| {
                TlsError::Configuration(format!("sslkey {}: {error}", key.display()))
            })?;
            builder
                .with_client_auth_cert(chain, key)
                .map_err(configuration)?
        }
    };
    config.alpn_protocols = vec![ALPN_POSTGRESQL.to_vec()];
    Ok(config)
}

fn configuration(error: impl fmt::Display) -> TlsError {
    TlsError::Configuration(error.to_string())
}

fn web_pki(
    settings: &TlsSettings,
    provider: &Arc<CryptoProvider>,
) -> Result<Arc<WebPkiServerVerifier>, TlsError> {
    let mut roots = RootCertStore::empty();
    match &settings.root_cert {
        Some(path) => {
            for certificate in CertificateDer::pem_file_iter(path).map_err(|error| {
                TlsError::Configuration(format!("sslrootcert {}: {error}", path.display()))
            })? {
                let certificate = certificate.map_err(|error| {
                    TlsError::Configuration(format!("sslrootcert {}: {error}", path.display()))
                })?;
                roots.add(certificate).map_err(configuration)?;
            }
        }
        None => roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned()),
    }
    WebPkiServerVerifier::builder_with_provider(Arc::new(roots), Arc::clone(provider))
        .build()
        .map_err(configuration)
}

/// `sslmode=require`: any certificate, but the handshake signatures are
/// still checked so the session keys belong to the presented certificate,
/// which channel binding relies on.
#[derive(Debug)]
struct AcceptAnyCertificate {
    provider: Arc<CryptoProvider>,
}

impl ServerCertVerifier for AcceptAnyCertificate {
    fn verify_server_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        certificate: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls12_signature(
            message,
            certificate,
            signature,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        certificate: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls13_signature(
            message,
            certificate,
            signature,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}

/// `sslmode=verify-ca`: a trusted chain for any host name.
#[derive(Debug)]
struct IgnoreHostName {
    inner: Arc<WebPkiServerVerifier>,
}

impl ServerCertVerifier for IgnoreHostName {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp_response: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        match self.inner.verify_server_cert(
            end_entity,
            intermediates,
            server_name,
            ocsp_response,
            now,
        ) {
            Err(rustls::Error::InvalidCertificate(
                CertificateError::NotValidForName | CertificateError::NotValidForNameContext { .. },
            )) => Ok(ServerCertVerified::assertion()),
            result => result,
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        certificate: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.inner
            .verify_tls12_signature(message, certificate, signature)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        certificate: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.inner
            .verify_tls13_signature(message, certificate, signature)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.inner.supported_verify_schemes()
    }
}
