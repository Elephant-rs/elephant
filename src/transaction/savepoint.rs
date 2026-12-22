use std::fmt;

use crate::client::Connection;
use crate::error::Error;
use crate::postgres::transaction as sql;
use crate::schema::Identifier;

/// A savepoint inside a transaction, which can be rolled back on its own.
///
/// Savepoints are named after their nesting depth (`elephant_savepoint_1`,
/// `elephant_savepoint_2`, ...), so names are deterministic and never come
/// from values. A savepoint dropped without `release` or `rollback` is
/// rolled back, the same way an abandoned transaction is.
pub struct Savepoint<'t> {
    connection: &'t mut Connection,
    name: Identifier,
    depth: usize,
    open: bool,
}

impl<'t> Savepoint<'t> {
    pub(crate) async fn open(connection: &'t mut Connection, depth: usize) -> Result<Self, Error> {
        let name = name(depth);
        connection.command(sql::savepoint(&name)).await?;
        Ok(Self {
            connection,
            name,
            depth,
            open: true,
        })
    }

    /// Keeps the savepoint's changes as part of the enclosing transaction.
    pub async fn release(mut self) -> Result<(), Error> {
        self.open = false;
        self.connection
            .command(sql::release_savepoint(&self.name))
            .await?;
        Ok(())
    }

    /// Undoes every change made since the savepoint was opened. The
    /// enclosing transaction stays usable, even after an error.
    pub async fn rollback(mut self) -> Result<(), Error> {
        self.open = false;
        self.connection
            .command(sql::rollback_to_savepoint(&self.name))
            .await?;
        self.connection
            .command(sql::release_savepoint(&self.name))
            .await?;
        Ok(())
    }

    /// Opens a savepoint nested inside this one.
    pub async fn savepoint(&mut self) -> Result<Savepoint<'_>, Error> {
        Savepoint::open(self.connection, self.depth + 1).await
    }

    pub(crate) fn connection(&mut self) -> &mut Connection {
        self.connection
    }
}

fn name(depth: usize) -> Identifier {
    Identifier::new(format!("elephant_savepoint_{depth}"))
}

impl Drop for Savepoint<'_> {
    fn drop(&mut self) {
        if self.open {
            self.connection
                .defer(sql::rollback_to_savepoint(&self.name));
            self.connection.defer(sql::release_savepoint(&self.name));
        }
    }
}

impl fmt::Debug for Savepoint<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Savepoint")
            .field("name", &self.name)
            .field("open", &self.open)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn savepoint_names_follow_the_nesting_depth() {
        assert_eq!(name(1).as_str(), "elephant_savepoint_1");
        assert_eq!(name(3).as_str(), "elephant_savepoint_3");
    }
}
