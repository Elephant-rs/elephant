use std::error::Error;
use std::fmt;
use std::io;

use crate::protocol::ErrorFields;

/// A failure to establish or keep a connection. Never contains the password.
#[derive(Debug)]
#[non_exhaustive]
pub enum ConnectionError {
    Io(io::Error),
    InvalidUrl {
        reason: &'static str,
    },
    UnsupportedParameter {
        name: String,
    },
    /// The `sslmode` requires TLS, and Elephant was built without the `tls`
    /// feature.
    TlsNotSupported {
        sslmode: String,
    },
    /// The `sslmode` requires TLS, and the server does not offer it.
    TlsRefused,
    /// The TLS handshake failed, for example because the server's
    /// certificate did not pass verification.
    TlsHandshake(io::Error),
    /// The TLS settings could not be used, such as an unreadable or invalid
    /// certificate file.
    TlsConfiguration {
        reason: String,
    },
    /// `channel_binding=require`, and authentication could not bind to the
    /// TLS channel (no TLS, or the server does not offer SCRAM-SHA-256-PLUS).
    ChannelBindingUnavailable,
    /// The connection was not established within `connect_timeout`.
    ConnectTimeout,
    /// The statement ran longer than the client-side statement timeout. It
    /// was cancelled on the server and the connection is still usable.
    StatementTimeout,
    MissingUser,
    /// The server asked for a password and none was configured.
    PasswordRequired,
    UnsupportedAuthentication {
        method: String,
    },
    Authentication(AuthenticationError),
    /// A previous operation was interrupted while sending a request, or the
    /// connection failed, so its protocol state is unknown and it cannot be
    /// used again. An operation interrupted while waiting for the server is
    /// recovered instead.
    Broken,
    /// A `COPY` statement was given parameters, which `COPY` cannot take.
    CopyWithParameters,
    /// The statement given to `copy_in` or `copy_out` did not start
    /// `COPY ... FROM STDIN` or `COPY ... TO STDOUT` respectively. It ran
    /// to completion.
    NotCopy,
}

impl fmt::Display for ConnectionError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(formatter, "I/O error: {error}"),
            Self::InvalidUrl { reason } => write!(formatter, "invalid connection URL: {reason}"),
            Self::UnsupportedParameter { name } => {
                write!(formatter, "unsupported connection parameter `{name}`")
            }
            Self::TlsNotSupported { sslmode } => write!(
                formatter,
                "sslmode={sslmode} requires TLS; enable Elephant's `tls` feature"
            ),
            Self::TlsRefused => formatter.write_str("the server does not support TLS"),
            Self::TlsHandshake(error) => write!(formatter, "TLS handshake failed: {error}"),
            Self::TlsConfiguration { reason } => {
                write!(formatter, "invalid TLS settings: {reason}")
            }
            Self::ChannelBindingUnavailable => formatter.write_str(
                "channel_binding=require, but authentication could not use channel binding",
            ),
            Self::ConnectTimeout => formatter.write_str("timed out while connecting"),
            Self::StatementTimeout => formatter
                .write_str("the statement exceeded the statement timeout and was cancelled"),
            Self::MissingUser => formatter.write_str("no user name was configured"),
            Self::PasswordRequired => {
                formatter.write_str("the server requires a password and none was configured")
            }
            Self::UnsupportedAuthentication { method } => {
                write!(formatter, "unsupported authentication method: {method}")
            }
            Self::Authentication(error) => write!(formatter, "authentication failed: {error}"),
            Self::Broken => formatter.write_str(
                "the connection was interrupted while sending a request and cannot be reused",
            ),
            Self::CopyWithParameters => formatter.write_str("COPY takes no parameters"),
            Self::NotCopy => formatter
                .write_str("the statement did not start the expected COPY FROM STDIN or TO STDOUT"),
        }
    }
}

impl Error for ConnectionError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Io(error) | Self::TlsHandshake(error) => Some(error),
            Self::Authentication(error) => Some(error),
            _ => None,
        }
    }
}

impl From<io::Error> for ConnectionError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

/// A failure in the authentication exchange detected by the client.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum AuthenticationError {
    InvalidServerMessage,
    /// The server's SCRAM nonce does not extend the client's nonce.
    NonceMismatch,
    /// The server's SCRAM signature is wrong: it did not prove it knows the password.
    InvalidServerSignature,
    /// The server reported a SCRAM error.
    ServerRejected,
    /// The operating system could not provide random bytes for the nonce.
    RandomUnavailable,
}

impl fmt::Display for AuthenticationError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::InvalidServerMessage => "invalid authentication message from the server",
            Self::NonceMismatch => "the server's SCRAM nonce does not match",
            Self::InvalidServerSignature => "the server's SCRAM signature is invalid",
            Self::ServerRejected => "the server rejected the SCRAM exchange",
            Self::RandomUnavailable => "no random bytes available for the SCRAM nonce",
        })
    }
}

impl Error for AuthenticationError {}

/// An error reported by the PostgreSQL server.
///
/// Field texts come from the server unchanged. Elephant adds no parameter
/// values to them, but the server's own detail may mention row data.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DatabaseError {
    fields: Box<Fields>,
}

/// Boxed so that `Result<T, Error>` stays small on the success path.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Fields {
    severity: String,
    code: String,
    message: String,
    detail: Option<String>,
    hint: Option<String>,
    position: Option<u32>,
    schema: Option<String>,
    table: Option<String>,
    column: Option<String>,
    data_type: Option<String>,
    constraint: Option<String>,
}

impl DatabaseError {
    pub(crate) fn from_fields(fields: ErrorFields) -> Self {
        let mut error = Fields {
            severity: String::new(),
            code: String::new(),
            message: String::new(),
            detail: None,
            hint: None,
            position: None,
            schema: None,
            table: None,
            column: None,
            data_type: None,
            constraint: None,
        };
        let mut localized_severity = None;
        for (field, value) in fields.0 {
            match field {
                b'S' => localized_severity = Some(value),
                b'V' => error.severity = value,
                b'C' => error.code = value,
                b'M' => error.message = value,
                b'D' => error.detail = Some(value),
                b'H' => error.hint = Some(value),
                b'P' => error.position = value.parse().ok(),
                b's' => error.schema = Some(value),
                b't' => error.table = Some(value),
                b'c' => error.column = Some(value),
                b'd' => error.data_type = Some(value),
                b'n' => error.constraint = Some(value),
                _ => {}
            }
        }
        if error.severity.is_empty() {
            error.severity = localized_severity.unwrap_or_default();
        }
        Self {
            fields: Box::new(error),
        }
    }

    /// `ERROR`, `FATAL` or `PANIC`, never localized when the server provides it.
    pub fn severity(&self) -> &str {
        &self.fields.severity
    }

    /// The SQLSTATE code, such as `23505` for a unique violation.
    pub fn code(&self) -> &str {
        &self.fields.code
    }

    /// SQLSTATE `40001`: a `SERIALIZABLE` or `REPEATABLE READ` transaction
    /// conflicted with a concurrent one. Retrying the whole transaction may
    /// succeed; Elephant never retries on its own.
    pub fn is_serialization_failure(&self) -> bool {
        self.code() == "40001"
    }

    /// SQLSTATE `40P01`: PostgreSQL aborted this transaction to break a
    /// deadlock.
    pub fn is_deadlock(&self) -> bool {
        self.code() == "40P01"
    }

    pub fn message(&self) -> &str {
        &self.fields.message
    }

    pub fn detail(&self) -> Option<&str> {
        self.fields.detail.as_deref()
    }

    pub fn hint(&self) -> Option<&str> {
        self.fields.hint.as_deref()
    }

    /// One-based character position of the error in the SQL text.
    pub fn position(&self) -> Option<u32> {
        self.fields.position
    }

    pub fn schema(&self) -> Option<&str> {
        self.fields.schema.as_deref()
    }

    pub fn table(&self) -> Option<&str> {
        self.fields.table.as_deref()
    }

    pub fn column(&self) -> Option<&str> {
        self.fields.column.as_deref()
    }

    pub fn data_type(&self) -> Option<&str> {
        self.fields.data_type.as_deref()
    }

    pub fn constraint(&self) -> Option<&str> {
        self.fields.constraint.as_deref()
    }
}

impl fmt::Display for DatabaseError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "{}: {} (SQLSTATE {})",
            self.fields.severity, self.fields.message, self.fields.code
        )
    }
}

impl Error for DatabaseError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn database_error_keeps_every_server_field() {
        let error = DatabaseError::from_fields(ErrorFields(vec![
            (b'S', "ERRO".to_owned()),
            (b'V', "ERROR".to_owned()),
            (b'C', "23505".to_owned()),
            (b'M', "duplicate key value".to_owned()),
            (b'D', "Key exists.".to_owned()),
            (b'H', "Use another key.".to_owned()),
            (b'P', "15".to_owned()),
            (b's', "public".to_owned()),
            (b't', "users".to_owned()),
            (b'c', "email".to_owned()),
            (b'd', "text".to_owned()),
            (b'n', "users_email_key".to_owned()),
        ]));

        assert_eq!(error.severity(), "ERROR");
        assert_eq!(error.code(), "23505");
        assert_eq!(error.message(), "duplicate key value");
        assert_eq!(error.detail(), Some("Key exists."));
        assert_eq!(error.hint(), Some("Use another key."));
        assert_eq!(error.position(), Some(15));
        assert_eq!(error.schema(), Some("public"));
        assert_eq!(error.table(), Some("users"));
        assert_eq!(error.column(), Some("email"));
        assert_eq!(error.data_type(), Some("text"));
        assert_eq!(error.constraint(), Some("users_email_key"));
        assert_eq!(
            error.to_string(),
            "ERROR: duplicate key value (SQLSTATE 23505)"
        );
    }

    #[test]
    fn localized_severity_is_used_when_no_other_is_sent() {
        let error = DatabaseError::from_fields(ErrorFields(vec![(b'S', "FATAL".to_owned())]));
        assert_eq!(error.severity(), "FATAL");
    }
}
