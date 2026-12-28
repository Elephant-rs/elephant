use std::fmt;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::time::Duration;

use super::{ChannelBinding, ConnectionError, SslMode};

/// Prepared statements kept per connection by default.
const DEFAULT_STATEMENT_CACHE_CAPACITY: usize = 100;

/// Options for opening a PostgreSQL connection.
///
/// Created with the builder methods or parsed from a URI such as
/// `postgres://user:password@host:5432/database?application_name=app`.
///
/// Supported URI parts: the `postgres` and `postgresql` schemes, a single
/// host (names, IPv4 or bracketed IPv6), an optional port, percent-encoded
/// user, password and database, and these query parameters, with libpq's
/// names and meanings:
///
/// | Parameter | Meaning |
/// |---|---|
/// | `application_name` | reported in `pg_stat_activity` |
/// | `sslmode` | [`SslMode`]: `disable`, `prefer` (default), `require`, `verify-ca`, `verify-full` |
/// | `sslrootcert` | PEM file of the authorities trusted by `verify-ca` and `verify-full` |
/// | `sslcert`, `sslkey` | PEM client certificate and key |
/// | `channel_binding` | [`ChannelBinding`]: `disable`, `prefer` (default), `require` |
/// | `connect_timeout` | seconds to wait for the connection and authentication |
/// | `options` | session settings as `-c name=value`, separated by spaces |
///
/// And two Elephant parameters:
///
/// | Parameter | Meaning |
/// |---|---|
/// | `statement_timeout_ms` | client-side limit per statement, cancelled on the server when exceeded |
/// | `statement_cache_capacity` | prepared statements kept per connection (default 100, `0` disables the cache, as PgBouncer in transaction mode needs) |
#[derive(Clone, PartialEq, Eq)]
pub struct ConnectOptions {
    host: String,
    port: u16,
    user: Option<String>,
    password: Option<String>,
    database: Option<String>,
    application_name: Option<String>,
    ssl_mode: SslMode,
    ssl_root_cert: Option<PathBuf>,
    ssl_cert: Option<PathBuf>,
    ssl_key: Option<PathBuf>,
    channel_binding: ChannelBinding,
    connect_timeout: Option<Duration>,
    statement_timeout: Option<Duration>,
    statement_cache_capacity: usize,
    session_parameters: Vec<(String, String)>,
}

impl Default for ConnectOptions {
    fn default() -> Self {
        Self::new()
    }
}

impl ConnectOptions {
    /// Options for `localhost:5432`, with no user yet.
    pub fn new() -> Self {
        Self {
            host: "localhost".to_owned(),
            port: 5432,
            user: None,
            password: None,
            database: None,
            application_name: None,
            ssl_mode: SslMode::default(),
            ssl_root_cert: None,
            ssl_cert: None,
            ssl_key: None,
            channel_binding: ChannelBinding::default(),
            connect_timeout: None,
            statement_timeout: None,
            statement_cache_capacity: DEFAULT_STATEMENT_CACHE_CAPACITY,
            session_parameters: Vec::new(),
        }
    }

    pub fn host(mut self, host: impl Into<String>) -> Self {
        self.host = host.into();
        self
    }

    pub fn port(mut self, port: u16) -> Self {
        self.port = port;
        self
    }

    pub fn user(mut self, user: impl Into<String>) -> Self {
        self.user = Some(user.into());
        self
    }

    pub fn password(mut self, password: impl Into<String>) -> Self {
        self.password = Some(password.into());
        self
    }

    /// The database to connect to. Defaults to the user name, as in libpq.
    pub fn database(mut self, database: impl Into<String>) -> Self {
        self.database = Some(database.into());
        self
    }

    pub fn application_name(mut self, application_name: impl Into<String>) -> Self {
        self.application_name = Some(application_name.into());
        self
    }

    pub fn ssl_mode(mut self, mode: SslMode) -> Self {
        self.ssl_mode = mode;
        self
    }

    /// A PEM file with the certificate authorities `verify-ca` and
    /// `verify-full` trust. Without it, the Mozilla root store is used.
    pub fn ssl_root_cert(mut self, path: impl Into<PathBuf>) -> Self {
        self.ssl_root_cert = Some(path.into());
        self
    }

    /// A PEM client certificate and its private key, for servers that
    /// authenticate clients by certificate.
    pub fn ssl_client_cert(mut self, cert: impl Into<PathBuf>, key: impl Into<PathBuf>) -> Self {
        self.ssl_cert = Some(cert.into());
        self.ssl_key = Some(key.into());
        self
    }

    pub fn channel_binding(mut self, mode: ChannelBinding) -> Self {
        self.channel_binding = mode;
        self
    }

    /// How long connecting, TLS and authentication may take together.
    pub fn connect_timeout(mut self, timeout: Duration) -> Self {
        self.connect_timeout = Some(timeout);
        self
    }

    /// A client-side limit for each statement. A statement that exceeds it
    /// is cancelled on the server, fails with
    /// [`ConnectionError::StatementTimeout`], and the connection stays
    /// usable. PostgreSQL's own `statement_timeout` setting can be used
    /// instead, through [`session_parameter`](Self::session_parameter).
    pub fn statement_timeout(mut self, timeout: Duration) -> Self {
        self.statement_timeout = Some(timeout);
        self
    }

    /// How many prepared statements each connection keeps. `0` disables
    /// the cache: every statement is parsed again, which connection poolers
    /// in transaction mode require.
    ///
    /// When a schema change alters the columns a cached statement returns,
    /// PostgreSQL refuses its next run with `0A000` (*cached plan must not
    /// change result type*). Outside a transaction the connection prepares
    /// it again and reruns it once; inside one the error is returned, since
    /// it aborted the transaction, and the statement is prepared again on
    /// its next use.
    pub fn statement_cache_capacity(mut self, capacity: usize) -> Self {
        self.statement_cache_capacity = capacity;
        self
    }

    /// A session setting applied when the connection starts, such as
    /// `search_path` or `statement_timeout`.
    pub fn session_parameter(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.session_parameters.push((name.into(), value.into()));
        self
    }

    pub(crate) fn host_name(&self) -> &str {
        &self.host
    }

    pub(crate) fn port_number(&self) -> u16 {
        self.port
    }

    pub(crate) fn user_name(&self) -> Option<&str> {
        self.user.as_deref()
    }

    pub(crate) fn password_value(&self) -> Option<&str> {
        self.password.as_deref()
    }

    pub(crate) fn database_name(&self) -> Option<&str> {
        self.database.as_deref().or(self.user.as_deref())
    }

    pub(crate) fn application_name_value(&self) -> Option<&str> {
        self.application_name.as_deref()
    }

    pub(crate) fn ssl_mode_value(&self) -> SslMode {
        self.ssl_mode
    }

    #[cfg_attr(not(feature = "tls"), allow(dead_code))]
    pub(crate) fn ssl_root_cert_path(&self) -> Option<&Path> {
        self.ssl_root_cert.as_deref()
    }

    #[cfg_attr(not(feature = "tls"), allow(dead_code))]
    pub(crate) fn ssl_client_cert_paths(&self) -> Option<(&Path, &Path)> {
        Some((self.ssl_cert.as_deref()?, self.ssl_key.as_deref()?))
    }

    pub(crate) fn channel_binding_value(&self) -> ChannelBinding {
        self.channel_binding
    }

    pub(crate) fn connect_timeout_value(&self) -> Option<Duration> {
        self.connect_timeout
    }

    pub(crate) fn statement_timeout_value(&self) -> Option<Duration> {
        self.statement_timeout
    }

    pub(crate) fn statement_cache_capacity_value(&self) -> usize {
        self.statement_cache_capacity
    }

    pub(crate) fn session_parameters(&self) -> &[(String, String)] {
        &self.session_parameters
    }
}

impl fmt::Debug for ConnectOptions {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ConnectOptions")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("user", &self.user)
            .field("password", &self.password.as_ref().map(|_| "<redacted>"))
            .field("database", &self.database)
            .field("application_name", &self.application_name)
            .field("ssl_mode", &self.ssl_mode)
            .field("ssl_root_cert", &self.ssl_root_cert)
            .field("ssl_cert", &self.ssl_cert)
            .field("ssl_key", &self.ssl_key)
            .field("channel_binding", &self.channel_binding)
            .field("connect_timeout", &self.connect_timeout)
            .field("statement_timeout", &self.statement_timeout)
            .field("statement_cache_capacity", &self.statement_cache_capacity)
            .field("session_parameters", &self.session_parameters)
            .finish()
    }
}

/// The connection target as a URL without the password or parameters,
/// such as `postgres://app@db.internal:5432/app`, safe to show in logs
/// and terminals.
impl fmt::Display for ConnectOptions {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("postgres://")?;
        if let Some(user) = &self.user {
            write!(formatter, "{}@", percent_encode(user))?;
        }
        if self.host.contains(':') {
            write!(formatter, "[{}]", self.host)?;
        } else {
            formatter.write_str(&self.host)?;
        }
        write!(formatter, ":{}", self.port)?;
        if let Some(database) = &self.database {
            write!(formatter, "/{}", percent_encode(database))?;
        }
        Ok(())
    }
}

fn percent_encode(value: &str) -> String {
    let mut encoded = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            encoded.push(char::from(byte));
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    encoded
}

impl FromStr for ConnectOptions {
    type Err = ConnectionError;

    fn from_str(url: &str) -> Result<Self, Self::Err> {
        parse_url(url)
    }
}

fn invalid(reason: &'static str) -> ConnectionError {
    ConnectionError::InvalidUrl { reason }
}

fn parse_url(url: &str) -> Result<ConnectOptions, ConnectionError> {
    let rest = url
        .strip_prefix("postgres://")
        .or_else(|| url.strip_prefix("postgresql://"))
        .ok_or(invalid("expected the postgres:// or postgresql:// scheme"))?;

    let (rest, query) = match rest.split_once('?') {
        Some((rest, query)) => (rest, Some(query)),
        None => (rest, None),
    };
    let (authority, path) = match rest.split_once('/') {
        Some((authority, path)) => (authority, Some(path)),
        None => (rest, None),
    };
    let (user_info, host_and_port) = match authority.rsplit_once('@') {
        Some((user_info, host_and_port)) => (Some(user_info), host_and_port),
        None => (None, authority),
    };

    let mut options = ConnectOptions::new();

    if let Some(user_info) = user_info {
        let (user, password) = match user_info.split_once(':') {
            Some((user, password)) => (user, Some(password)),
            None => (user_info, None),
        };
        if !user.is_empty() {
            options.user = Some(percent_decode(user)?);
        }
        if let Some(password) = password {
            options.password = Some(percent_decode(password)?);
        }
    }

    let (host, port) = split_host_and_port(host_and_port)?;
    if !host.is_empty() {
        options.host = host.to_owned();
    }
    if let Some(port) = port {
        options.port = port;
    }

    if let Some(path) = path.filter(|path| !path.is_empty()) {
        options.database = Some(percent_decode(path)?);
    }

    for pair in query.into_iter().flat_map(|query| query.split('&')) {
        if pair.is_empty() {
            continue;
        }
        let (name, value) = pair
            .split_once('=')
            .ok_or(invalid("query parameters must be name=value"))?;
        let name = percent_decode(name)?;
        let value = percent_decode(value)?;
        match name.as_str() {
            "application_name" => options.application_name = Some(value),
            "sslmode" => {
                options.ssl_mode = value.parse().map_err(|_| invalid("unknown sslmode"))?;
            }
            "sslrootcert" => options.ssl_root_cert = Some(value.into()),
            "sslcert" => options.ssl_cert = Some(value.into()),
            "sslkey" => options.ssl_key = Some(value.into()),
            "channel_binding" => {
                options.channel_binding = value
                    .parse()
                    .map_err(|_| invalid("unknown channel_binding"))?;
            }
            "connect_timeout" => {
                let seconds = value
                    .parse::<u64>()
                    .map_err(|_| invalid("connect_timeout must be whole seconds"))?;
                // libpq treats zero as "no timeout".
                options.connect_timeout = (seconds > 0).then(|| Duration::from_secs(seconds));
            }
            "statement_timeout_ms" => {
                let milliseconds = value
                    .parse::<u64>()
                    .map_err(|_| invalid("statement_timeout_ms must be whole milliseconds"))?;
                options.statement_timeout =
                    (milliseconds > 0).then(|| Duration::from_millis(milliseconds));
            }
            "statement_cache_capacity" => {
                options.statement_cache_capacity = value
                    .parse()
                    .map_err(|_| invalid("statement_cache_capacity must be a number"))?;
            }
            "options" => options
                .session_parameters
                .extend(command_line_options(&value)?),
            _ => return Err(ConnectionError::UnsupportedParameter { name }),
        }
    }

    Ok(options)
}

/// libpq's `options`: `-c name=value` settings separated by spaces, with
/// `\ ` for a literal space.
fn command_line_options(value: &str) -> Result<Vec<(String, String)>, ConnectionError> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut characters = value.chars();
    while let Some(character) = characters.next() {
        match character {
            '\\' => word.extend(characters.next()),
            ' ' => {
                if !word.is_empty() {
                    words.push(std::mem::take(&mut word));
                }
            }
            _ => word.push(character),
        }
    }
    if !word.is_empty() {
        words.push(word);
    }

    let mut settings = Vec::new();
    let mut words = words.into_iter();
    while let Some(word) = words.next() {
        let setting = match word.strip_prefix("-c") {
            Some("") => words.next(),
            Some(setting) => Some(setting.to_owned()),
            None => word.strip_prefix("--").map(str::to_owned),
        }
        .ok_or(invalid("options must be -c name=value settings"))?;
        let (name, value) = setting
            .split_once('=')
            .ok_or(invalid("options must be -c name=value settings"))?;
        settings.push((name.replace('-', "_"), value.to_owned()));
    }
    Ok(settings)
}

fn split_host_and_port(value: &str) -> Result<(&str, Option<u16>), ConnectionError> {
    if value.contains(',') {
        return Err(invalid("multiple hosts are not supported"));
    }
    let (host, port) = if let Some(bracketed) = value.strip_prefix('[') {
        let (host, rest) = bracketed
            .split_once(']')
            .ok_or(invalid("unterminated IPv6 address"))?;
        match rest {
            "" => (host, None),
            _ => (
                host,
                Some(
                    rest.strip_prefix(':')
                        .ok_or(invalid("unexpected characters after IPv6 address"))?,
                ),
            ),
        }
    } else {
        match value.split_once(':') {
            Some((host, port)) => (host, Some(port)),
            None => (value, None),
        }
    };
    let port = match port {
        None | Some("") => None,
        Some(port) => Some(
            port.parse::<u16>()
                .ok()
                .filter(|port| *port != 0)
                .ok_or(invalid("invalid port"))?,
        ),
    };
    Ok((host, port))
}

fn percent_decode(value: &str) -> Result<String, ConnectionError> {
    let bytes = value.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            let digits = bytes
                .get(index + 1..index + 3)
                .and_then(|digits| std::str::from_utf8(digits).ok())
                .and_then(|digits| u8::from_str_radix(digits, 16).ok())
                .ok_or(invalid("invalid percent-encoding"))?;
            decoded.push(digits);
            index += 3;
        } else {
            decoded.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(decoded).map_err(|_| invalid("percent-encoded text is not UTF-8"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(url: &str) -> Result<ConnectOptions, ConnectionError> {
        url.parse()
    }

    #[test]
    fn full_url() {
        let options =
            parse("postgres://app:secret@db.internal:6543/main?application_name=api").unwrap();

        assert_eq!(options.host_name(), "db.internal");
        assert_eq!(options.port_number(), 6543);
        assert_eq!(options.user_name(), Some("app"));
        assert_eq!(options.password_value(), Some("secret"));
        assert_eq!(options.database_name(), Some("main"));
        assert_eq!(options.application_name_value(), Some("api"));
    }

    #[test]
    fn defaults_follow_libpq() {
        let options = parse("postgresql://app@").unwrap();

        assert_eq!(options.host_name(), "localhost");
        assert_eq!(options.port_number(), 5432);
        assert_eq!(options.password_value(), None);
        assert_eq!(options.database_name(), Some("app"));
    }

    #[test]
    fn display_never_shows_the_password() {
        let options = parse("postgres://app%20user:s3cr%40t@[::1]:6432/my%2Fdb?sslmode=disable");
        let shown = options.map(|options| options.to_string()).ok();
        assert_eq!(
            shown.as_deref(),
            Some("postgres://app%20user@[::1]:6432/my%2Fdb")
        );
        assert_eq!(
            ConnectOptions::new().host("db").to_string(),
            "postgres://db:5432"
        );
    }

    #[test]
    fn percent_encoded_credentials_and_database() {
        let options = parse("postgres://us%40er:p%3Ass%2Fw%25rd@localhost/my%20db").unwrap();

        assert_eq!(options.user_name(), Some("us@er"));
        assert_eq!(options.password_value(), Some("p:ss/w%rd"));
        assert_eq!(options.database_name(), Some("my db"));
    }

    #[test]
    fn ipv6_hosts() {
        let options = parse("postgres://app@[::1]:5433/db").unwrap();
        assert_eq!(options.host_name(), "::1");
        assert_eq!(options.port_number(), 5433);

        assert_eq!(
            parse("postgres://app@[::1]/db").unwrap().port_number(),
            5432
        );
    }

    #[test]
    fn tls_parameters() {
        let options = parse(
            "postgres://app@db.internal/app?sslmode=verify-full&sslrootcert=/ca.pem\
             &sslcert=/client.pem&sslkey=/client.key&channel_binding=require",
        )
        .unwrap();
        assert_eq!(options.ssl_mode_value(), SslMode::VerifyFull);
        assert_eq!(options.ssl_root_cert_path(), Some(Path::new("/ca.pem")));
        assert_eq!(
            options.ssl_client_cert_paths(),
            Some((Path::new("/client.pem"), Path::new("/client.key")))
        );
        assert_eq!(options.channel_binding_value(), ChannelBinding::Require);

        let defaults = parse("postgres://app@localhost/db").unwrap();
        assert_eq!(defaults.ssl_mode_value(), SslMode::Prefer);
        assert_eq!(defaults.channel_binding_value(), ChannelBinding::Prefer);

        assert!(matches!(
            parse("postgres://app@localhost/db?sslmode=allow"),
            Err(ConnectionError::InvalidUrl { .. })
        ));
        assert!(matches!(
            parse("postgres://app@localhost/db?channel_binding=always"),
            Err(ConnectionError::InvalidUrl { .. })
        ));
    }

    #[test]
    fn timeouts_cache_and_session_settings() {
        let options = parse(
            "postgres://app@localhost/db?connect_timeout=5&statement_timeout_ms=250\
             &statement_cache_capacity=0&options=-c%20search_path%3Dapp%20-cstatement_timeout%3D1s\
             %20--lock-timeout%3D2s",
        )
        .unwrap();
        assert_eq!(
            options.connect_timeout_value(),
            Some(Duration::from_secs(5))
        );
        assert_eq!(
            options.statement_timeout_value(),
            Some(Duration::from_millis(250))
        );
        assert_eq!(options.statement_cache_capacity_value(), 0);
        assert_eq!(
            options.session_parameters(),
            [
                ("search_path".to_owned(), "app".to_owned()),
                ("statement_timeout".to_owned(), "1s".to_owned()),
                ("lock_timeout".to_owned(), "2s".to_owned()),
            ]
        );

        let defaults = parse("postgres://app@localhost/db?connect_timeout=0").unwrap();
        assert_eq!(defaults.connect_timeout_value(), None);
        assert_eq!(defaults.statement_cache_capacity_value(), 100);
        assert!(matches!(
            parse("postgres://app@localhost/db?options=search_path%3Dapp"),
            Err(ConnectionError::InvalidUrl { .. })
        ));
    }

    #[test]
    fn invalid_urls_are_errors() {
        for url in [
            "mysql://app@localhost/db",
            "postgres://app@localhost:99999/db",
            "postgres://app@localhost:0/db",
            "postgres://app@localhost:port/db",
            "postgres://app@a,b/db",
            "postgres://app@[::1/db",
            "postgres://app@localhost/db?application_name",
            "postgres://a%zzb@localhost/db",
            "postgres://a%ffb@localhost/db",
        ] {
            assert!(
                matches!(parse(url), Err(ConnectionError::InvalidUrl { .. })),
                "{url}"
            );
        }
    }

    #[test]
    fn unknown_parameters_are_errors() {
        assert!(matches!(
            parse("postgres://app@localhost/db?target_session_attrs=any"),
            Err(ConnectionError::UnsupportedParameter { name }) if name == "target_session_attrs"
        ));
    }

    #[test]
    fn debug_redacts_the_password() {
        let options = ConnectOptions::new().user("app").password("hunter2");
        let debug = format!("{options:?}");

        assert!(!debug.contains("hunter2"));
        assert!(debug.contains("<redacted>"));
    }
}
