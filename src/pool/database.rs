use std::fmt;
use std::sync::Arc;
use std::time::Instant;

use crate::client::{ConnectOptions, Connection};
use crate::error::Error;
use crate::transaction::{Transaction, TransactionOptions};

use super::core::{Checkout, PoolCore, Pooled};
use super::{PoolOptions, PooledConnection};

impl Pooled for Connection {
    fn created_at(&self) -> Instant {
        Connection::created_at(self)
    }

    fn recycle(&mut self) -> bool {
        Connection::recycle(self)
    }
}

pub(crate) struct Shared {
    pub(crate) pool: PoolCore<Connection>,
    connect: ConnectOptions,
}

/// A pool of PostgreSQL connections: the application's handle to the
/// database.
///
/// Cloning is cheap and every clone shares the same pool. Each execution
/// through `&Database` borrows a connection for that statement only; use
/// [`transaction`](Self::transaction) or [`acquire`](Self::acquire) when
/// several statements need the same session.
///
/// Queries are still built with [`Elephant`](crate::Elephant), which performs
/// no I/O; `Database` only executes them.
#[derive(Clone)]
pub struct Database {
    shared: Arc<Shared>,
}

impl Database {
    /// Creates a pool for a URI such as
    /// `postgres://user:password@host:5432/database` and opens its minimum
    /// connections.
    pub async fn connect(pool: PoolOptions, url: &str) -> Result<Self, Error> {
        let options: ConnectOptions = url.parse()?;
        Self::connect_with(pool, options).await
    }

    pub async fn connect_with(pool: PoolOptions, options: ConnectOptions) -> Result<Self, Error> {
        pool.validate()?;
        let database = Self {
            shared: Arc::new(Shared {
                pool: PoolCore::new(pool),
                connect: options,
            }),
        };
        for _ in 0..pool.min_connections {
            let connection = Connection::connect_with(&database.shared.connect).await?;
            database.shared.pool.add_idle(connection, Instant::now());
        }
        Ok(database)
    }

    /// Borrows a connection for exclusive use until the returned handle is
    /// dropped. Waits, in arrival order, for at most the acquire timeout.
    pub async fn acquire(&self) -> Result<PooledConnection, Error> {
        crate::observability::acquire(self.acquire_connection()).await
    }

    async fn acquire_connection(&self) -> Result<PooledConnection, Error> {
        let (lease, checkout) = self.shared.pool.checkout().await?;
        let connection = match checkout {
            Checkout::Reuse(connection) => connection,
            Checkout::Open => match Connection::connect_with(&self.shared.connect).await {
                Ok(connection) => connection,
                Err(error) => {
                    self.shared.pool.abandon_open();
                    return Err(error);
                }
            },
        };
        Ok(PooledConnection::new(
            connection,
            Arc::clone(&self.shared),
            lease,
        ))
    }

    /// Starts a transaction on a connection borrowed from the pool.
    pub async fn transaction(&self) -> Result<Transaction<'static>, Error> {
        self.transaction_with(TransactionOptions::new()).await
    }

    pub async fn transaction_with(
        &self,
        options: TransactionOptions,
    ) -> Result<Transaction<'static>, Error> {
        let connection = self.acquire().await?;
        Transaction::begin_pooled(connection, options).await
    }

    /// Closes the pool. Waiting and future acquisitions fail with
    /// [`PoolError::Closed`](super::PoolError::Closed); idle connections are
    /// closed now and connections in use when they are returned, so
    /// statements already running finish normally.
    pub async fn close(&self) {
        for connection in self.shared.pool.close() {
            // The pool is going away either way; a failed goodbye only means
            // the server already closed the session.
            let _ = connection.close().await;
        }
    }

    pub(crate) fn options(&self) -> &PoolOptions {
        self.shared.pool.options()
    }
}

impl fmt::Debug for Database {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Database")
            .field("pool", self.options())
            .field("connect", &self.shared.connect)
            .finish()
    }
}
