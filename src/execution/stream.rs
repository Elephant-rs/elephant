//! Streaming execution: the rows of a statement are read from the server
//! and decoded one at a time, so a large result is never held in memory.

use std::fmt;
use std::marker::PhantomData;

use crate::client::{Connection, StreamedStatement};
use crate::error::Error;
use crate::pool::PooledConnection;
use crate::postgres::CompiledQuery;

use super::{Executor, FromRow};

/// The session a stream reads from: borrowed from the executor, or a pooled
/// connection taken from a `&Database` for as long as the stream lives.
pub enum Session<'a> {
    Borrowed(&'a mut Connection),
    Pooled(Box<PooledConnection>),
}

impl Session<'_> {
    fn connection(&mut self) -> &mut Connection {
        match self {
            Self::Borrowed(connection) => connection,
            Self::Pooled(connection) => connection,
        }
    }
}

/// The rows of a running statement, decoded into `R` one at a time with
/// [`next`](Self::next).
///
/// The stream holds its session until it is dropped: a `&mut` connection,
/// transaction or savepoint stays borrowed, and a stream started on
/// `&Database` keeps one pooled connection. Rows are read as they arrive,
/// and the server waits while the application processes them.
///
/// Dropping the stream before its last row leaves the session usable: on
/// its next use it finishes the statement, cancelling it if the remaining
/// rows do not arrive within 100 ms, before it runs anything else. Inside a
/// transaction a cancelled statement aborts the transaction, as any failed
/// statement does in PostgreSQL: the next query fails with
/// `in_failed_sql_transaction` (25P02) and `commit` with
/// [`TransactionError::RolledBack`](crate::TransactionError::RolledBack).
/// To stop early without losing the transaction, limit the query instead
/// (`LIMIT`, or a narrower `WHERE`), or stream it in a savepoint and roll
/// that back.
///
/// ```no_run
/// # async fn example(db: &elephant::Database) -> Result<(), elephant::Error> {
/// let mut rows = elephant::Elephant::new()
///     .raw("SELECT g FROM generate_series(1, 1000000) AS g")
///     .stream_as::<i32>(db)
///     .await?;
/// let mut total = 0_i64;
/// while let Some(value) = rows.next().await? {
///     total += i64::from(value);
/// }
/// # Ok(()) }
/// ```
///
/// A session that is streaming cannot run another statement until the
/// stream is dropped:
///
/// ```compile_fail
/// # async fn example(mut connection: elephant::Connection) -> Result<(), elephant::Error> {
/// let sql = elephant::Elephant::new();
/// let mut rows = sql.raw("SELECT 1").stream(&mut connection).await?;
/// sql.raw("SELECT 2").execute(&mut connection).await?;
/// rows.next().await?;
/// # Ok(()) }
/// ```
#[must_use = "a stream reads nothing until `next` is awaited"]
pub struct RowStream<'a, R> {
    session: Session<'a>,
    statement: StreamedStatement,
    rows: PhantomData<fn() -> R>,
}

impl<R: FromRow> RowStream<'_, R> {
    /// The next row, or `None` after the last one.
    ///
    /// A database error raised while the statement runs, such as a
    /// division by zero in a later row, is returned after the rows that
    /// preceded it.
    pub async fn next(&mut self) -> Result<Option<R>, Error> {
        let connection = self.session.connection();
        match connection.next_streamed_row(&mut self.statement).await? {
            Some(row) => Ok(Some(R::from_row(row)?)),
            None => Ok(None),
        }
    }
}

impl<R> fmt::Debug for RowStream<'_, R> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("RowStream").finish_non_exhaustive()
    }
}

/// Sends `query` on a session of `executor` and returns its rows as a
/// stream.
pub(crate) async fn stream<'e, R, E: Executor + 'e>(
    query: &CompiledQuery,
    executor: E,
) -> Result<RowStream<'e, R>, Error> {
    let mut session = executor.session().await?;
    let statement = session.connection().start_stream(query).await?;
    Ok(RowStream {
        session,
        statement,
        rows: PhantomData,
    })
}
