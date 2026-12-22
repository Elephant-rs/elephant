use std::fmt;

use crate::client::Connection;
use crate::error::Error;
use crate::pool::PooledConnection;
use crate::postgres::transaction as sql;

use super::{Savepoint, TransactionError, TransactionOptions};

/// An open PostgreSQL transaction.
///
/// `commit` and `rollback` consume it. A transaction dropped without either
/// is rolled back: `Drop` cannot wait for the server, so a `ROLLBACK` is
/// scheduled on the session and runs before its next statement, whether the
/// session goes back to the pool or stays with its owner. Nothing else ever
/// runs inside the abandoned transaction.
pub struct Transaction<'c> {
    connection: Session<'c>,
    open: bool,
}

enum Session<'c> {
    Dedicated(&'c mut Connection),
    Pooled(Box<PooledConnection>),
}

impl<'c> Transaction<'c> {
    pub(crate) async fn begin_dedicated(
        connection: &'c mut Connection,
        options: TransactionOptions,
    ) -> Result<Self, Error> {
        Self::begin(Session::Dedicated(connection), options).await
    }

    pub(crate) async fn begin_pooled(
        connection: PooledConnection,
        options: TransactionOptions,
    ) -> Result<Self, Error> {
        Self::begin(Session::Pooled(Box::new(connection)), options).await
    }

    async fn begin(
        mut connection: Session<'c>,
        options: TransactionOptions,
    ) -> Result<Self, Error> {
        connection.get().command(sql::begin(&options)).await?;
        Ok(Self {
            connection,
            open: true,
        })
    }

    /// `pg_advisory_xact_lock(key)`: waits for the advisory lock `key`,
    /// held until this transaction commits or rolls back. Session-level
    /// locks are on [`Connection`].
    pub async fn advisory_xact_lock(&mut self, key: i64) -> Result<(), Error> {
        self.connection.get().advisory_xact_lock(key).await
    }

    /// `pg_try_advisory_xact_lock(key)`: takes the transaction-level advisory
    /// lock if it is free, without waiting. Returns whether it was taken.
    pub async fn try_advisory_xact_lock(&mut self, key: i64) -> Result<bool, Error> {
        self.connection.get().try_advisory_xact_lock(key).await
    }

    /// Makes the transaction's changes permanent.
    ///
    /// Fails with [`TransactionError::RolledBack`] when an earlier error had
    /// aborted the transaction: PostgreSQL then rolls back instead.
    pub async fn commit(mut self) -> Result<(), Error> {
        self.open = false;
        let tag = self
            .connection
            .get()
            .command(sql::COMMIT.to_owned())
            .await?;
        if tag == sql::ROLLBACK {
            return Err(TransactionError::RolledBack.into());
        }
        Ok(())
    }

    pub async fn rollback(mut self) -> Result<(), Error> {
        self.open = false;
        self.connection
            .get()
            .command(sql::ROLLBACK.to_owned())
            .await?;
        Ok(())
    }

    /// Opens a savepoint inside this transaction.
    pub async fn savepoint(&mut self) -> Result<Savepoint<'_>, Error> {
        Savepoint::open(self.connection.get(), 1).await
    }

    pub(crate) fn connection(&mut self) -> &mut Connection {
        self.connection.get()
    }
}

impl Session<'_> {
    fn get(&mut self) -> &mut Connection {
        match self {
            Self::Dedicated(connection) => connection,
            Self::Pooled(connection) => connection,
        }
    }
}

impl Drop for Transaction<'_> {
    fn drop(&mut self) {
        if self.open {
            self.connection.get().defer(sql::ROLLBACK.to_owned());
        }
    }
}

impl fmt::Debug for Transaction<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Transaction")
            .field("open", &self.open)
            .finish_non_exhaustive()
    }
}

impl Connection {
    /// Starts a transaction on this session.
    pub async fn transaction(&mut self) -> Result<Transaction<'_>, Error> {
        Transaction::begin_dedicated(self, TransactionOptions::new()).await
    }

    pub async fn transaction_with(
        &mut self,
        options: TransactionOptions,
    ) -> Result<Transaction<'_>, Error> {
        Transaction::begin_dedicated(self, options).await
    }
}
