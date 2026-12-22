use std::fmt;
use std::str::FromStr;

/// When to use TLS, with libpq's names.
///
/// The default is [`Prefer`](Self::Prefer), as in libpq: it encrypts when the
/// server supports TLS and otherwise connects without it, so existing
/// servers keep working. It does not verify the server, so it protects only
/// against passive eavesdropping. Use [`VerifyFull`](Self::VerifyFull) in
/// production.
///
/// TLS needs the `tls` feature. Without it, `prefer` connects without TLS and
/// the modes that require TLS fail with
/// [`ConnectionError::TlsNotSupported`](super::ConnectionError::TlsNotSupported).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SslMode {
    /// Never use TLS.
    Disable,
    /// Use TLS when the server supports it, without verifying it.
    #[default]
    Prefer,
    /// Require TLS, without verifying the server's certificate.
    Require,
    /// Require TLS and a certificate signed by a trusted authority.
    VerifyCa,
    /// Require TLS, a trusted certificate and a matching host name.
    VerifyFull,
}

impl SslMode {
    pub(crate) fn requires_tls(self) -> bool {
        matches!(self, Self::Require | Self::VerifyCa | Self::VerifyFull)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Disable => "disable",
            Self::Prefer => "prefer",
            Self::Require => "require",
            Self::VerifyCa => "verify-ca",
            Self::VerifyFull => "verify-full",
        }
    }
}

impl FromStr for SslMode {
    type Err = UnknownMode;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Ok(match value {
            "disable" => Self::Disable,
            "prefer" => Self::Prefer,
            "require" => Self::Require,
            "verify-ca" => Self::VerifyCa,
            "verify-full" => Self::VerifyFull,
            _ => return Err(UnknownMode),
        })
    }
}

impl fmt::Display for SslMode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// Whether SCRAM authentication binds itself to the TLS channel
/// (`SCRAM-SHA-256-PLUS`), proving that no one relays the connection.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ChannelBinding {
    Disable,
    /// Bind when TLS is in use and the server offers it.
    #[default]
    Prefer,
    /// Fail unless authentication used channel binding.
    Require,
}

impl FromStr for ChannelBinding {
    type Err = UnknownMode;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Ok(match value {
            "disable" => Self::Disable,
            "prefer" => Self::Prefer,
            "require" => Self::Require,
            _ => return Err(UnknownMode),
        })
    }
}

/// A mode name that is not one of the documented values.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UnknownMode;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ssl_modes_parse_by_libpq_name() {
        for mode in [
            SslMode::Disable,
            SslMode::Prefer,
            SslMode::Require,
            SslMode::VerifyCa,
            SslMode::VerifyFull,
        ] {
            assert_eq!(mode.as_str().parse(), Ok(mode));
        }
        assert_eq!("allow".parse::<SslMode>(), Err(UnknownMode));
        assert_eq!(SslMode::default(), SslMode::Prefer);
    }

    #[test]
    fn channel_binding_modes_parse() {
        assert_eq!("require".parse(), Ok(ChannelBinding::Require));
        assert_eq!("disable".parse(), Ok(ChannelBinding::Disable));
        assert_eq!("prefer".parse(), Ok(ChannelBinding::Prefer));
        assert_eq!("always".parse::<ChannelBinding>(), Err(UnknownMode));
    }
}
