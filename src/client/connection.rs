mod authentication;

use std::collections::VecDeque;
use std::num::NonZeroU32;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::decode::{Row, RowColumn};
use crate::error::Error;
use crate::observability;
use crate::postgres::session::{self, AdvisoryLock};
use crate::postgres::{CompiledQuery, transaction};
use crate::protocol::{
    self, BackendMessage, BindParameter, HEADER_LENGTH, ProtocolError, TransactionStatus,
};
use crate::schema::Identifier;
use crate::transport::Transport;

use super::parameter::{self, EncodedParameter};
use super::statement_cache::{Plan, StatementCache};
use super::{
    CancelToken, ConnectOptions, ConnectionError, CopyIn, CopyOut, DatabaseError, Notification,
    TextResult, establish,
};

/// How long a connection whose previous operation was abandoned waits for
/// that operation to finish on its own before cancelling it.
const RECOVERY_GRACE: Duration = Duration::from_millis(100);

/// Rows a streamed statement asks for at a time inside a transaction.
/// There the portal survives each `Sync`, so the stream can stop between
/// batches, or after draining at most one, without cancelling the
/// statement, which would abort the transaction.
const STREAM_BATCH_ROWS: u32 = 1000;

/// SQLSTATEs after which a cached prepared statement can no longer be used:
/// it no longer exists, or its result type changed.
const INVALID_SQL_STATEMENT_NAME: &str = "26000";
const FEATURE_NOT_SUPPORTED: &str = "0A000";

/// A single PostgreSQL session.
///
/// Statements are sent with the extended query protocol, one at a time,
/// and prepared statements are cached per connection (see
/// [`ConnectOptions::statement_cache_capacity`]). `COPY`, which takes no
/// parameters, uses the simple query protocol.
///
/// If a future returned by `query` or `execute` is dropped while waiting
/// for the server, the connection recovers on its next use: it reads the
/// abandoned responses and, when they take longer than a moment, cancels
/// the abandoned statement first. If the future is dropped while sending,
/// the connection fails with [`ConnectionError::Broken`] from then on.
pub struct Connection {
    transport: Transport,
    state: State,
    transaction_status: TransactionStatus,
    /// Statements that must run before the next command, such as the
    /// rollback of a transaction that was dropped without being finished.
    pending: Vec<String>,
    statements: StatementCache,
    /// The statement being prepared by the request in flight, cached once
    /// the server confirms it.
    preparing: Option<Preparing>,
    /// Prepared statements to close with the next request.
    closing: Vec<String>,
    statement_timeout: Option<Duration>,
    cancel: Option<CancelToken>,
    parameters: Vec<(String, String)>,
    /// Notifications received and not yet returned by `next_notification`.
    notifications: VecDeque<Notification>,
    /// Whether `listen` was called: a recycled session then runs
    /// `UNLISTEN *`.
    listening: bool,
    /// Whether the request in flight used the extended query protocol,
    /// which ends with `Sync`, rather than the simple one.
    extended: bool,
    /// Whether the request in flight returns at most one batch of a
    /// streamed statement: if abandoned, it is drained rather than
    /// cancelled.
    bounded: bool,
    /// Session advisory locks taken with `advisory_lock` and not released.
    /// A recycled session holding any runs `pg_advisory_unlock_all()`.
    advisory_locks: u64,
    buffer: Vec<u8>,
    created_at: Instant,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    /// The server is waiting for a new request.
    Ready,
    /// A request is being written. If interrupted, the server may hold part
    /// of a message, and nothing can be sent safely afterwards.
    Writing,
    /// A request was sent and its responses were not read to `ReadyForQuery`.
    Busy,
    /// A `COPY FROM STDIN` is waiting for data. If abandoned, it is aborted
    /// with `CopyFail`.
    CopyIn,
    /// The connection failed and cannot be used again.
    Broken,
}

struct Preparing {
    sql: String,
    parameter_types: Vec<u32>,
    name: String,
}

/// One step of a `COPY TO STDOUT`.
pub(crate) enum CopyOutput {
    Data(Vec<u8>),
    Done(u64),
}

/// The outcome of one statement.
struct Response {
    rows: Vec<Row>,
    affected: u64,
    tag: String,
    /// The row limit stopped the statement before its last row.
    suspended: bool,
}

/// What has been read of the responses to one request.
#[derive(Default)]
struct Progress {
    columns: Arc<[RowColumn]>,
    affected: u64,
    tag: String,
    suspended: bool,
    error: Option<DatabaseError>,
}

/// One step of reading the responses to a request.
enum Step {
    Row(Row),
    /// `ReadyForQuery`: the request is finished and the session is ready.
    Ready,
}

/// A request that was sent; what is needed to finish it.
struct Sent {
    /// The statement ran from the cache, so an error saying it no longer
    /// exists removes it from the cache.
    cached: bool,
    parameter_types: Vec<u32>,
}

/// A statement whose rows are read one at a time with
/// [`Connection::next_streamed_row`].
pub(crate) struct StreamedStatement {
    sql: String,
    sent: Sent,
    progress: Progress,
    finished: bool,
    /// The rows are asked for in batches of [`STREAM_BATCH_ROWS`].
    batched: bool,
    /// The statement to send again if it fails as a forgotten cached
    /// statement, as [`Connection::exchange`] does: kept only outside a
    /// transaction and until the first row.
    retry: Option<CompiledQuery>,
}

/// How an exchange asks for results.
#[derive(Clone, Copy)]
struct Mode {
    /// Prepared statements are cached; ad hoc SQL from tools is not.
    cache: bool,
    binary_results: bool,
    /// Zero for every row.
    max_rows: u32,
}

impl Mode {
    const TYPED: Self = Self {
        cache: true,
        binary_results: true,
        max_rows: 0,
    };
}

impl Connection {
    /// Connects using a URI such as `postgres://user:password@host:5432/database`.
    pub async fn connect(url: &str) -> Result<Self, Error> {
        let options: ConnectOptions = url.parse()?;
        Self::connect_with(&options).await
    }

    pub async fn connect_with(options: &ConnectOptions) -> Result<Self, Error> {
        match options.connect_timeout_value() {
            Some(timeout) => tokio::time::timeout(timeout, Self::establish(options))
                .await
                .map_err(|_| ConnectionError::ConnectTimeout)?,
            None => Self::establish(options).await,
        }
    }

    async fn establish(options: &ConnectOptions) -> Result<Self, Error> {
        let user = options.user_name().ok_or(ConnectionError::MissingUser)?;
        let transport = establish::open(options, options.ssl_mode_value()).await?;
        let mut connection = Self {
            transport,
            state: State::Busy,
            transaction_status: TransactionStatus::Idle,
            pending: Vec::new(),
            statements: StatementCache::new(options.statement_cache_capacity_value()),
            preparing: None,
            closing: Vec::new(),
            statement_timeout: options.statement_timeout_value(),
            cancel: None,
            parameters: Vec::new(),
            notifications: VecDeque::new(),
            listening: false,
            extended: true,
            bounded: false,
            advisory_locks: 0,
            buffer: Vec::new(),
            created_at: Instant::now(),
        };

        let mut startup = vec![("user", user), ("client_encoding", "UTF8")];
        if let Some(database) = options.database_name() {
            startup.push(("database", database));
        }
        if let Some(application_name) = options.application_name_value() {
            startup.push(("application_name", application_name));
        }
        for (name, value) in options.session_parameters() {
            startup.push((name, value));
        }
        connection.buffer.clear();
        protocol::startup(&mut connection.buffer, &startup)?;
        connection.flush().await?;

        connection.authenticate(options, user).await?;
        connection.finish_startup(options).await?;
        Ok(connection)
    }

    async fn finish_startup(&mut self, options: &ConnectOptions) -> Result<(), Error> {
        loop {
            match self.receive().await? {
                BackendMessage::ParameterStatus { name, value } => self.set_parameter(name, value),
                BackendMessage::BackendKeyData {
                    process_id,
                    secret_key,
                } => {
                    self.cancel = Some(CancelToken::new(
                        Arc::new(options.clone()),
                        self.transport.is_tls(),
                        process_id,
                        secret_key,
                    ));
                }
                BackendMessage::NoticeResponse(fields) => observability::notice(&fields),
                BackendMessage::NotificationResponse(notification) => {
                    self.notifications.push_back(notification.into());
                }
                BackendMessage::ReadyForQuery(status) => {
                    self.transaction_status = status;
                    self.state = State::Ready;
                    return Ok(());
                }
                BackendMessage::ErrorResponse(fields) => {
                    return Err(DatabaseError::from_fields(fields).into());
                }
                other => return Err(unexpected(&other).into()),
            }
        }
    }

    /// A run-time parameter reported by the server, such as
    /// `server_version` or `TimeZone`. Kept current as the server reports
    /// changes.
    pub fn server_parameter(&self, name: &str) -> Option<&str> {
        self.parameters
            .iter()
            .find(|(parameter, _)| parameter == name)
            .map(|(_, value)| value.as_str())
    }

    /// A handle that cancels the statement this connection is running, from
    /// another task. `None` when the server sent no cancellation key, as
    /// some connection poolers do.
    pub fn cancel_token(&self) -> Option<CancelToken> {
        self.cancel.clone()
    }

    /// Whether the session is encrypted with TLS.
    pub fn is_tls(&self) -> bool {
        self.transport.is_tls()
    }

    fn set_parameter(&mut self, name: String, value: String) {
        match self
            .parameters
            .iter_mut()
            .find(|(parameter, _)| *parameter == name)
        {
            Some(entry) => entry.1 = value,
            None => self.parameters.push((name, value)),
        }
    }

    /// Runs a statement and returns its rows.
    pub async fn query(&mut self, query: &CompiledQuery) -> Result<Vec<Row>, Error> {
        Ok(self.run(query).await?.rows)
    }

    /// Runs a statement and returns the number of rows it affected, or zero
    /// for statements that report no count.
    pub async fn execute(&mut self, query: &CompiledQuery) -> Result<u64, Error> {
        Ok(self.run(query).await?.affected)
    }

    /// Runs one ad hoc SQL statement, without parameters or statement
    /// caching, and returns at most `max_rows` rows with every value in
    /// PostgreSQL's text output, whatever its type. It is meant for tools
    /// that display results, such as a console.
    ///
    /// When the statement has more rows, the result is marked truncated
    /// and the rest is never sent. A statement that modifies rows still
    /// runs to completion.
    pub async fn query_text(
        &mut self,
        sql: &str,
        max_rows: NonZeroU32,
    ) -> Result<TextResult, Error> {
        let query = CompiledQuery {
            sql: sql.to_owned(),
            parameters: Vec::new(),
        };
        let mode = Mode {
            cache: false,
            binary_results: false,
            max_rows: max_rows.get(),
        };
        let response = observability::query(sql, async {
            self.clean_up().await?;
            self.exchange(&query, mode).await
        })
        .await?;
        Ok(TextResult::new(
            response.rows,
            response.tag,
            response.suspended,
        )?)
    }

    /// `LISTEN "channel"`: notifications on the channel are delivered to
    /// this session, and returned by [`next_notification`](Self::next_notification).
    /// The channel is an identifier, quoted as such.
    ///
    /// Listen on a dedicated connection. A pooled connection that listened
    /// runs `UNLISTEN *` before it is reused.
    pub async fn listen(&mut self, channel: &str) -> Result<(), Error> {
        self.command(session::listen(&Identifier::new(channel)))
            .await?;
        self.listening = true;
        Ok(())
    }

    /// `UNLISTEN "channel"`.
    pub async fn unlisten(&mut self, channel: &str) -> Result<(), Error> {
        self.command(session::unlisten(&Identifier::new(channel)))
            .await
            .map(drop)
    }

    /// Sends a notification with `pg_notify(channel, payload)`, both bound
    /// as parameters. Inside a transaction, it is delivered on commit.
    pub async fn notify(&mut self, channel: &str, payload: &str) -> Result<(), Error> {
        self.run(&session::notify(channel, payload)).await.map(drop)
    }

    /// Waits for the next notification on a channel this session listens
    /// to. Notifications that arrived while other statements ran are
    /// returned first, in order. Cancel-safe.
    pub async fn next_notification(&mut self) -> Result<Notification, Error> {
        if let Some(notification) = self.notifications.pop_front() {
            return Ok(notification);
        }
        self.clean_up().await?;
        loop {
            match self.receive().await? {
                BackendMessage::NotificationResponse(notification) => {
                    return Ok(notification.into());
                }
                BackendMessage::ParameterStatus { name, value } => self.set_parameter(name, value),
                BackendMessage::NoticeResponse(fields) => observability::notice(&fields),
                // An error outside a statement is fatal, such as the server
                // shutting down.
                BackendMessage::ErrorResponse(fields) => {
                    self.state = State::Broken;
                    return Err(DatabaseError::from_fields(fields).into());
                }
                other => {
                    self.state = State::Broken;
                    return Err(unexpected(&other).into());
                }
            }
        }
    }

    /// `pg_advisory_lock(key)`: waits for the session-level advisory lock
    /// `key`. It is held until `advisory_unlock` or the end of the session,
    /// across transactions; taking it again nests.
    ///
    /// A pooled connection holding session advisory locks releases them all
    /// before it is reused. For a lock released with the transaction, use
    /// [`Transaction::advisory_xact_lock`](crate::Transaction::advisory_xact_lock).
    pub async fn advisory_lock(&mut self, key: i64) -> Result<(), Error> {
        self.run(&session::advisory_lock(AdvisoryLock::Lock, key))
            .await?;
        self.advisory_locks += 1;
        Ok(())
    }

    /// `pg_try_advisory_lock(key)`: takes the session-level advisory lock if
    /// it is free, without waiting. Returns whether it was taken.
    pub async fn try_advisory_lock(&mut self, key: i64) -> Result<bool, Error> {
        let acquired = self
            .boolean(&session::advisory_lock(AdvisoryLock::TryLock, key))
            .await?;
        if acquired {
            self.advisory_locks += 1;
        }
        Ok(acquired)
    }

    /// `pg_advisory_unlock(key)`: releases one hold of the session-level
    /// advisory lock. Returns `false` when this session did not hold it.
    pub async fn advisory_unlock(&mut self, key: i64) -> Result<bool, Error> {
        let released = self
            .boolean(&session::advisory_lock(AdvisoryLock::Unlock, key))
            .await?;
        if released {
            self.advisory_locks = self.advisory_locks.saturating_sub(1);
        }
        Ok(released)
    }

    /// `pg_advisory_xact_lock(key)`, released when the transaction ends.
    pub(crate) async fn advisory_xact_lock(&mut self, key: i64) -> Result<(), Error> {
        self.run(&session::advisory_lock(AdvisoryLock::XactLock, key))
            .await
            .map(drop)
    }

    /// `pg_try_advisory_xact_lock(key)`.
    pub(crate) async fn try_advisory_xact_lock(&mut self, key: i64) -> Result<bool, Error> {
        self.boolean(&session::advisory_lock(AdvisoryLock::TryXactLock, key))
            .await
    }

    async fn boolean(&mut self, query: &CompiledQuery) -> Result<bool, Error> {
        let rows = self.run(query).await?.rows;
        match rows.first() {
            Some(row) => Ok(row.get::<bool, usize>(0)?),
            None => Err(ProtocolError::UnexpectedMessage { message: b'C' }.into()),
        }
    }

    /// Starts a `COPY ... FROM STDIN`, such as one built with
    /// [`Elephant::copy_from_stdin`](crate::Elephant::copy_from_stdin), and
    /// returns the handle that streams its data.
    pub async fn copy_in(&mut self, query: &CompiledQuery) -> Result<CopyIn<'_>, Error> {
        self.start_copy(query, true).await?;
        Ok(CopyIn::new(self))
    }

    /// Starts a `COPY ... TO STDOUT`, such as one built with
    /// [`Elephant::copy_to_stdout`](crate::Elephant::copy_to_stdout), and
    /// returns the handle that streams its data.
    pub async fn copy_out(&mut self, query: &CompiledQuery) -> Result<CopyOut<'_>, Error> {
        self.start_copy(query, false).await?;
        Ok(CopyOut::new(self))
    }

    async fn start_copy(&mut self, query: &CompiledQuery, copy_in: bool) -> Result<(), Error> {
        if !query.parameters.is_empty() {
            return Err(ConnectionError::CopyWithParameters.into());
        }
        observability::query(&query.sql, async {
            self.clean_up().await?;
            self.buffer.clear();
            protocol::query(&mut self.buffer, &query.sql)?;
            self.extended = false;
            self.send_request().await?;
            loop {
                match self.receive().await? {
                    BackendMessage::CopyInResponse if copy_in => {
                        self.state = State::CopyIn;
                        return Ok(());
                    }
                    BackendMessage::CopyOutResponse if !copy_in => return Ok(()),
                    BackendMessage::CopyInResponse => {
                        self.state = State::CopyIn;
                        self.recover().await?;
                        return Err(ConnectionError::NotCopy.into());
                    }
                    BackendMessage::ErrorResponse(fields) => {
                        self.drain().await?;
                        return Err(DatabaseError::from_fields(fields).into());
                    }
                    BackendMessage::ReadyForQuery(status) => {
                        self.transaction_status = status;
                        self.state = State::Ready;
                        return Err(ConnectionError::NotCopy.into());
                    }
                    BackendMessage::ParameterStatus { name, value } => {
                        self.set_parameter(name, value);
                    }
                    BackendMessage::NoticeResponse(fields) => observability::notice(&fields),
                    BackendMessage::NotificationResponse(notification) => {
                        self.notifications.push_back(notification.into());
                    }
                    // The responses of a statement that is not the expected
                    // copy, read up to `ReadyForQuery`.
                    _ => {}
                }
            }
        })
        .await
    }

    /// Runs SQL that may hold several statements, with the simple query
    /// protocol, as migrations need. Without an explicit transaction, the
    /// statements run in one implicit transaction. It takes no parameters.
    #[cfg(feature = "migrate")]
    pub(crate) async fn execute_script(&mut self, sql: &str) -> Result<(), Error> {
        observability::query(sql, async {
            self.clean_up().await?;
            self.buffer.clear();
            protocol::query(&mut self.buffer, sql)?;
            self.extended = false;
            self.send_request().await?;
            self.read_response().await.map(drop)
        })
        .await
    }

    pub(crate) async fn send_copy_data(&mut self, data: &[u8]) -> Result<(), Error> {
        if self.state != State::CopyIn {
            return Err(ConnectionError::Broken.into());
        }
        self.buffer.clear();
        protocol::copy_data(&mut self.buffer, data)?;
        self.state = State::Writing;
        self.flush().await?;
        self.state = State::CopyIn;
        Ok(())
    }

    pub(crate) async fn finish_copy_in(&mut self) -> Result<u64, Error> {
        if self.state != State::CopyIn {
            return Err(ConnectionError::Broken.into());
        }
        self.buffer.clear();
        protocol::copy_done(&mut self.buffer)?;
        self.send_request().await?;
        Ok(self.read_response().await?.affected)
    }

    pub(crate) async fn abort_copy_in(&mut self, reason: &str) -> Result<(), Error> {
        if self.state != State::CopyIn {
            return Err(ConnectionError::Broken.into());
        }
        self.buffer.clear();
        protocol::copy_fail(&mut self.buffer, reason)?;
        self.send_request().await?;
        match self.read_response().await {
            Ok(_) | Err(Error::Database(_)) => Ok(()),
            Err(error) => Err(error),
        }
    }

    /// The next `CopyData` of a `COPY TO STDOUT`, or the number of rows
    /// copied once the server has finished.
    pub(crate) async fn receive_copy_data(&mut self) -> Result<CopyOutput, Error> {
        let mut rows = 0;
        let mut error = None;
        loop {
            match self.receive().await? {
                BackendMessage::CopyData(data) => return Ok(CopyOutput::Data(data)),
                BackendMessage::CopyDone => {}
                BackendMessage::CommandComplete { tag } => rows = affected_rows(&tag),
                BackendMessage::ErrorResponse(fields) => {
                    error = Some(DatabaseError::from_fields(fields));
                }
                BackendMessage::ParameterStatus { name, value } => self.set_parameter(name, value),
                BackendMessage::NoticeResponse(fields) => observability::notice(&fields),
                BackendMessage::NotificationResponse(notification) => {
                    self.notifications.push_back(notification.into());
                }
                BackendMessage::ReadyForQuery(status) => {
                    self.transaction_status = status;
                    self.state = State::Ready;
                    return match error {
                        Some(error) => Err(error.into()),
                        None => Ok(CopyOutput::Done(rows)),
                    };
                }
                other => {
                    self.state = State::Broken;
                    return Err(unexpected(&other).into());
                }
            }
        }
    }

    /// Ends the session politely.
    pub async fn close(mut self) -> Result<(), Error> {
        self.buffer.clear();
        protocol::terminate(&mut self.buffer)?;
        self.flush().await?;
        self.transport
            .shutdown()
            .await
            .map_err(ConnectionError::Io)?;
        Ok(())
    }

    /// Prepares the session to serve another caller. Returns `false` when
    /// it cannot: it is broken or the server closed it.
    ///
    /// A session that may be inside a transaction is not reused as it is: a
    /// `ROLLBACK` is scheduled to run before its next command, followed by
    /// `UNLISTEN *` if it listened and `pg_advisory_unlock_all()` if it holds
    /// session advisory locks. A session still waiting for an abandoned
    /// statement or copy recovers on its next use.
    pub(crate) fn recycle(&mut self) -> bool {
        match self.state {
            State::Writing | State::Broken => return false,
            State::Ready if self.transport.closed_or_unsolicited() => return false,
            State::Ready | State::Busy | State::CopyIn => {}
        }
        let rollback_scheduled = self.pending.iter().any(|sql| sql == transaction::ROLLBACK);
        let may_be_in_transaction =
            self.state != State::Ready || self.transaction_status != TransactionStatus::Idle;
        if may_be_in_transaction && !rollback_scheduled {
            self.defer(transaction::ROLLBACK.to_owned());
        }
        if self.listening {
            self.defer(session::UNLISTEN_ALL.to_owned());
            self.listening = false;
        }
        if self.advisory_locks > 0 {
            self.defer(session::ADVISORY_UNLOCK_ALL.to_owned());
            self.advisory_locks = 0;
        }
        self.notifications.clear();
        true
    }

    pub(crate) fn created_at(&self) -> Instant {
        self.created_at
    }

    /// Schedules a statement to run before the next command.
    pub(crate) fn defer(&mut self, sql: String) {
        self.pending.push(sql);
    }

    /// Runs a statement without parameters, such as `BEGIN` or `COMMIT`,
    /// and returns its command tag.
    pub(crate) async fn command(&mut self, sql: String) -> Result<String, Error> {
        self.run(&CompiledQuery {
            sql,
            parameters: Vec::new(),
        })
        .await
        .map(|response| response.tag)
    }

    async fn run(&mut self, query: &CompiledQuery) -> Result<Response, Error> {
        observability::query(&query.sql, async {
            self.clean_up().await?;
            self.exchange(query, Mode::TYPED).await
        })
        .await
    }

    /// Whether an abandoned exchange or a deferred statement, such as the
    /// `ROLLBACK` of a dropped transaction, is still to run. Until it runs,
    /// the session may hold locks.
    pub(crate) fn needs_clean_up(&self) -> bool {
        self.state != State::Ready || !self.pending.is_empty()
    }

    /// Finishes an abandoned exchange and runs the deferred statements.
    pub(crate) async fn clean_up(&mut self) -> Result<(), Error> {
        self.recover().await?;
        while !self.pending.is_empty() {
            let sql = self.pending.remove(0);
            self.exchange(
                &CompiledQuery {
                    sql,
                    parameters: Vec::new(),
                },
                Mode::TYPED,
            )
            .await?;
        }
        Ok(())
    }

    /// Brings the session back to `Ready` after an abandoned operation.
    async fn recover(&mut self) -> Result<(), Error> {
        match self.state {
            State::Ready => Ok(()),
            State::Writing | State::Broken => Err(ConnectionError::Broken.into()),
            State::CopyIn => {
                self.buffer.clear();
                protocol::copy_fail(&mut self.buffer, "the COPY was abandoned by the client")?;
                self.send_request().await?;
                self.drain().await
            }
            State::Busy if self.bounded => match self.statement_timeout {
                None => self.drain().await,
                Some(timeout) => match tokio::time::timeout(timeout, self.drain()).await {
                    Ok(result) => result,
                    Err(_) => self.cancel_and_drain().await,
                },
            },
            State::Busy => match tokio::time::timeout(RECOVERY_GRACE, self.drain()).await {
                Ok(result) => result,
                Err(_) => self.cancel_and_drain().await,
            },
        }
    }

    async fn cancel_and_drain(&mut self) -> Result<(), Error> {
        if let Some(token) = &self.cancel
            && let Err(error) = token.cancel().await
        {
            self.state = State::Broken;
            return Err(error);
        }
        self.drain().await
    }

    /// Reads and discards responses up to `ReadyForQuery`, keeping the
    /// session state they report. Cancel-safe.
    async fn drain(&mut self) -> Result<(), Error> {
        loop {
            match self.receive().await? {
                BackendMessage::ReadyForQuery(status) => {
                    self.transaction_status = status;
                    self.state = State::Ready;
                    self.bounded = false;
                    self.preparing = None;
                    return Ok(());
                }
                BackendMessage::ParseComplete => self.prepared(),
                BackendMessage::ParameterStatus { name, value } => self.set_parameter(name, value),
                BackendMessage::NoticeResponse(fields) => observability::notice(&fields),
                BackendMessage::NotificationResponse(notification) => {
                    self.notifications.push_back(notification.into());
                }
                _ => {}
            }
        }
    }

    /// Runs one statement. A cached statement that fails because the
    /// server no longer has it, or because a schema change altered its
    /// result columns, is prepared and run again once, when no transaction
    /// is open: the failure happened before it ran, and the implicit
    /// transaction it ran in was rolled back. Inside a transaction the
    /// error has aborted the transaction and is returned.
    async fn exchange(&mut self, query: &CompiledQuery, mode: Mode) -> Result<Response, Error> {
        let retry = self.transaction_status == TransactionStatus::Idle;
        let (result, forgotten) = self.exchange_once(query, mode).await;
        if retry && forgotten {
            return self.exchange_once(query, mode).await.0;
        }
        result
    }

    /// Runs one statement and reports whether its failure removed it from
    /// the cache.
    async fn exchange_once(
        &mut self,
        query: &CompiledQuery,
        mode: Mode,
    ) -> (Result<Response, Error>, bool) {
        match self.send_and_read(query, mode).await {
            Ok(response) => (Ok(response), false),
            Err((error, Some(sent))) => {
                let forgotten = self.forget_failed_statement(&error, &query.sql, &sent);
                (Err(error), forgotten)
            }
            Err((error, None)) => (Err(error), false),
        }
    }

    async fn send_and_read(
        &mut self,
        query: &CompiledQuery,
        mode: Mode,
    ) -> Result<Response, (Error, Option<Sent>)> {
        let sent = self
            .send_statement(query, mode)
            .await
            .map_err(|error| (error, None))?;
        let result = match self.statement_timeout {
            None => self.read_response().await,
            Some(timeout) => match tokio::time::timeout(timeout, self.read_response()).await {
                Ok(result) => result,
                Err(_) => {
                    return Err(match self.cancel_and_drain().await {
                        Ok(()) => (ConnectionError::StatementTimeout.into(), None),
                        Err(error) => (error, None),
                    });
                }
            },
        };
        result.map_err(|error| (error, Some(sent)))
    }

    /// Writes Parse (unless cached), Bind, Describe, Execute and Sync for
    /// one statement, after which the session is `Busy`.
    async fn send_statement(&mut self, query: &CompiledQuery, mode: Mode) -> Result<Sent, Error> {
        if self.state != State::Ready {
            return Err(ConnectionError::Broken.into());
        }

        let encoded = query
            .parameters
            .iter()
            .enumerate()
            .map(|(index, value)| parameter::encode(index + 1, value))
            .collect::<Result<Vec<EncodedParameter>, _>>()?;
        let parameter_types: Vec<u32> =
            encoded.iter().map(|parameter| parameter.type_oid).collect();
        let bind: Vec<BindParameter<'_>> = encoded
            .iter()
            .map(|parameter| BindParameter {
                binary: parameter.binary,
                value: parameter.bytes.as_deref(),
            })
            .collect();
        let plan = if mode.cache {
            self.statements.plan(&query.sql, &parameter_types)
        } else {
            Plan::Unnamed
        };

        self.buffer.clear();
        for name in self.closing.drain(..) {
            protocol::close_statement(&mut self.buffer, &name)?;
        }
        let statement = match &plan {
            Plan::Prepared(name) => name.as_str(),
            Plan::Prepare { name, evict } => {
                if let Some(evicted) = evict {
                    protocol::close_statement(&mut self.buffer, evicted)?;
                }
                protocol::parse(&mut self.buffer, name, &query.sql, &parameter_types)?;
                name.as_str()
            }
            Plan::Unnamed => {
                protocol::parse(&mut self.buffer, "", &query.sql, &parameter_types)?;
                ""
            }
        };
        protocol::bind(&mut self.buffer, statement, &bind, mode.binary_results)?;
        self.extended = true;
        protocol::describe_portal(&mut self.buffer)?;
        protocol::execute(&mut self.buffer, mode.max_rows)?;
        protocol::sync(&mut self.buffer)?;
        if let Plan::Prepare { name, .. } = &plan {
            self.preparing = Some(Preparing {
                sql: query.sql.clone(),
                parameter_types: parameter_types.clone(),
                name: name.clone(),
            });
        }

        self.send_request().await?;
        Ok(Sent {
            cached: matches!(plan, Plan::Prepared(_)),
            parameter_types,
        })
    }

    /// A cached statement the server no longer has, or whose result type
    /// changed, is prepared again next time. Returns whether it was
    /// forgotten.
    fn forget_failed_statement(&mut self, error: &Error, sql: &str, sent: &Sent) -> bool {
        if let Error::Database(error) = error
            && sent.cached
            && matches!(
                error.code(),
                INVALID_SQL_STATEMENT_NAME | FEATURE_NOT_SUPPORTED
            )
            && let Some(name) = self.statements.forget(sql, &sent.parameter_types)
        {
            // Closing a statement that no longer exists is not an error.
            self.closing.push(name);
            return true;
        }
        false
    }

    /// Sends a statement whose rows are then read one at a time, so a
    /// large result is never held in memory at once.
    pub(crate) async fn start_stream(
        &mut self,
        query: &CompiledQuery,
    ) -> Result<StreamedStatement, Error> {
        observability::query(&query.sql, async {
            self.clean_up().await?;
            let batched = self.transaction_status == TransactionStatus::InTransaction;
            let mode = if batched {
                Mode {
                    max_rows: STREAM_BATCH_ROWS,
                    ..Mode::TYPED
                }
            } else {
                Mode::TYPED
            };
            let retry = (self.transaction_status == TransactionStatus::Idle).then(|| query.clone());
            let sent = self.send_statement(query, mode).await?;
            self.bounded = batched;
            Ok(StreamedStatement {
                sql: query.sql.clone(),
                sent,
                progress: Progress::default(),
                finished: false,
                batched,
                retry,
            })
        })
        .await
    }

    /// The next row of a streamed statement, or `None` once it finished.
    ///
    /// Cancel-safe: if the stream is abandoned, the session stays `Busy`
    /// and recovers on its next use. Outside a transaction it cancels the
    /// statement when the rest of its rows do not arrive within a moment;
    /// inside one it reads the rest of the current batch, and a stream
    /// abandoned between batches leaves nothing to recover. The statement
    /// timeout applies to each wait for a row.
    pub(crate) async fn next_streamed_row(
        &mut self,
        statement: &mut StreamedStatement,
    ) -> Result<Option<Row>, Error> {
        loop {
            if statement.finished {
                return Ok(None);
            }
            let step = match self.statement_timeout {
                None => self.read_step(&mut statement.progress).await,
                Some(timeout) => {
                    match tokio::time::timeout(timeout, self.read_step(&mut statement.progress))
                        .await
                    {
                        Ok(step) => step,
                        Err(_) => {
                            statement.finished = true;
                            self.cancel_and_drain().await?;
                            return Err(ConnectionError::StatementTimeout.into());
                        }
                    }
                }
            };
            match step {
                Ok(Step::Row(row)) => {
                    statement.retry = None;
                    return Ok(Some(row));
                }
                Ok(Step::Ready) => match statement.progress.error.take() {
                    None if statement.batched && statement.progress.suspended => {
                        statement.progress.suspended = false;
                        if let Err(error) = self.request_next_batch().await {
                            statement.finished = true;
                            return Err(error);
                        }
                    }
                    None => {
                        statement.finished = true;
                        return Ok(None);
                    }
                    Some(error) => {
                        let error = Error::from(error);
                        let forgotten =
                            self.forget_failed_statement(&error, &statement.sql, &statement.sent);
                        match statement.retry.take() {
                            Some(query) if forgotten => {
                                statement.progress = Progress::default();
                                match self.send_statement(&query, Mode::TYPED).await {
                                    Ok(sent) => statement.sent = sent,
                                    Err(error) => {
                                        statement.finished = true;
                                        return Err(error);
                                    }
                                }
                            }
                            _ => {
                                statement.finished = true;
                                return Err(error);
                            }
                        }
                    }
                },
                Err(error) => {
                    statement.finished = true;
                    return Err(error);
                }
            }
        }
    }

    /// Asks the suspended portal of a streamed statement for its next
    /// batch of rows.
    async fn request_next_batch(&mut self) -> Result<(), Error> {
        self.buffer.clear();
        protocol::execute(&mut self.buffer, STREAM_BATCH_ROWS)?;
        protocol::sync(&mut self.buffer)?;
        self.send_request().await?;
        self.bounded = true;
        Ok(())
    }

    /// Reads the responses to one request, up to `ReadyForQuery`.
    /// Cancel-safe: if dropped, the session stays `Busy` and recovers.
    async fn read_response(&mut self) -> Result<Response, Error> {
        let mut progress = Progress::default();
        let mut rows = Vec::new();
        loop {
            match self.read_step(&mut progress).await? {
                Step::Row(row) => rows.push(row),
                Step::Ready => {
                    return match progress.error {
                        Some(error) => Err(error.into()),
                        None => Ok(Response {
                            rows,
                            affected: progress.affected,
                            tag: progress.tag,
                            suspended: progress.suspended,
                        }),
                    };
                }
            }
        }
    }

    /// Reads responses up to the next row or `ReadyForQuery`, recording
    /// the rest in `progress`. Cancel-safe between messages.
    async fn read_step(&mut self, progress: &mut Progress) -> Result<Step, Error> {
        loop {
            match self.receive().await? {
                BackendMessage::ParseComplete => self.prepared(),
                BackendMessage::BindComplete
                | BackendMessage::CloseComplete
                | BackendMessage::ParameterDescription
                | BackendMessage::NoData
                | BackendMessage::EmptyQueryResponse
                | BackendMessage::CopyOutResponse
                | BackendMessage::CopyData(_)
                | BackendMessage::CopyDone => {}
                BackendMessage::NotificationResponse(notification) => {
                    self.notifications.push_back(notification.into());
                }
                BackendMessage::CopyInResponse => {
                    // `COPY FROM STDIN` sent through `query`, `execute` or a
                    // script: the copy is failed. In the extended protocol
                    // the server ignored the `Sync` already sent, so it is
                    // sent again.
                    self.buffer.clear();
                    protocol::copy_fail(
                        &mut self.buffer,
                        "use Connection::copy_in for COPY FROM STDIN",
                    )?;
                    if self.extended {
                        protocol::sync(&mut self.buffer)?;
                    }
                    self.send_request().await?;
                }
                BackendMessage::NoticeResponse(fields) => observability::notice(&fields),
                BackendMessage::ParameterStatus { name, value } => self.set_parameter(name, value),
                BackendMessage::RowDescription(fields) => {
                    progress.columns = fields
                        .into_iter()
                        .map(|field| RowColumn {
                            name: field.name,
                            type_oid: field.type_oid,
                            binary: field.binary,
                        })
                        .collect();
                }
                BackendMessage::DataRow(values) => {
                    if values.len() != progress.columns.len() {
                        self.state = State::Broken;
                        return Err(ProtocolError::InvalidField {
                            message: b'D',
                            field: "column count",
                        }
                        .into());
                    }
                    return Ok(Step::Row(Row::new(Arc::clone(&progress.columns), values)));
                }
                // Outside a transaction, the `Sync` already sent closes the
                // suspended portal; inside one, a streamed statement asks
                // for its next batch.
                BackendMessage::PortalSuspended => progress.suspended = true,
                BackendMessage::CommandComplete { tag: complete } => {
                    progress.affected = affected_rows(&complete);
                    progress.tag = complete;
                }
                BackendMessage::ErrorResponse(fields) => {
                    progress.error = Some(DatabaseError::from_fields(fields));
                }
                BackendMessage::ReadyForQuery(status) => {
                    self.transaction_status = status;
                    self.state = State::Ready;
                    self.bounded = false;
                    self.preparing = None;
                    return Ok(Step::Ready);
                }
                other => {
                    self.state = State::Broken;
                    return Err(unexpected(&other).into());
                }
            }
        }
    }

    /// The server confirmed the statement being prepared.
    fn prepared(&mut self) {
        if let Some(preparing) = self.preparing.take() {
            self.statements
                .remember(&preparing.sql, &preparing.parameter_types, preparing.name);
        }
    }

    /// Sends the request in `buffer`, after which the session is `Busy`.
    async fn send_request(&mut self) -> Result<(), ConnectionError> {
        self.state = State::Writing;
        self.flush().await?;
        self.state = State::Busy;
        Ok(())
    }

    async fn flush(&mut self) -> Result<(), ConnectionError> {
        observability::sent(self.buffer.len());
        if let Err(error) = self.transport.send(&self.buffer).await {
            self.state = State::Broken;
            return Err(ConnectionError::Io(error));
        }
        Ok(())
    }

    /// Reads one message. Cancel-safe: a message is consumed from the
    /// transport only once it is complete.
    async fn receive(&mut self) -> Result<BackendMessage, Error> {
        loop {
            let buffered = self.transport.buffered();
            if let Some(header) = buffered.first_chunk::<HEADER_LENGTH>() {
                let (tag, length) = protocol::header(*header).inspect_err(|_| {
                    self.state = State::Broken;
                })?;
                let total = HEADER_LENGTH + length;
                if buffered.len() >= total {
                    let message = protocol::decode(tag, &buffered[HEADER_LENGTH..total]);
                    self.transport.consume(total);
                    observability::received(tag, total);
                    return message.map_err(|error| {
                        self.state = State::Broken;
                        error.into()
                    });
                }
            }
            if let Err(error) = self.transport.fill().await {
                self.state = State::Broken;
                return Err(ConnectionError::Io(error).into());
            }
        }
    }
}

impl std::fmt::Debug for Connection {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Connection")
            .field("state", &self.state)
            .field("transaction_status", &self.transaction_status)
            .field("tls", &self.transport.is_tls())
            .finish_non_exhaustive()
    }
}

fn unexpected(message: &BackendMessage) -> ProtocolError {
    let tag = match message {
        BackendMessage::Authentication(_) => b'R',
        BackendMessage::ParameterStatus { .. } => b'S',
        BackendMessage::BackendKeyData { .. } => b'K',
        BackendMessage::ReadyForQuery(_) => b'Z',
        BackendMessage::ParseComplete => b'1',
        BackendMessage::BindComplete => b'2',
        BackendMessage::CloseComplete => b'3',
        BackendMessage::ParameterDescription => b't',
        BackendMessage::RowDescription(_) => b'T',
        BackendMessage::NoData => b'n',
        BackendMessage::DataRow(_) => b'D',
        BackendMessage::CommandComplete { .. } => b'C',
        BackendMessage::EmptyQueryResponse => b'I',
        BackendMessage::PortalSuspended => b's',
        BackendMessage::ErrorResponse(_) => b'E',
        BackendMessage::NoticeResponse(_) => b'N',
        BackendMessage::NotificationResponse(_) => b'A',
        BackendMessage::CopyInResponse => b'G',
        BackendMessage::CopyOutResponse => b'H',
        BackendMessage::CopyData(_) => b'd',
        BackendMessage::CopyDone => b'c',
    };
    ProtocolError::UnexpectedMessage { message: tag }
}

/// The row count at the end of a command tag such as `UPDATE 3` or
/// `INSERT 0 1`. Tags without a count, such as `CREATE TABLE`, count zero.
fn affected_rows(tag: &str) -> u64 {
    tag.rsplit(' ')
        .next()
        .and_then(|count| count.parse().ok())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn affected_rows_from_command_tags() {
        assert_eq!(affected_rows("INSERT 0 3"), 3);
        assert_eq!(affected_rows("UPDATE 12"), 12);
        assert_eq!(affected_rows("DELETE 0"), 0);
        assert_eq!(affected_rows("SELECT 5"), 5);
        assert_eq!(affected_rows("CREATE TABLE"), 0);
    }
}
