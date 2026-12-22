use std::fmt;
use std::ops::{Deref, DerefMut};
use std::sync::Arc;
use std::time::Instant;

use crate::client::Connection;

use super::core::Lease;
use super::database::Shared;

/// A connection borrowed from a [`Database`](super::Database), returned to
/// the pool when dropped.
///
/// It dereferences to [`Connection`]. A connection returned inside an
/// unfinished transaction, holding session advisory locks or in the middle
/// of an exchange is cleaned up (`ROLLBACK`, unlock, drain) in a background
/// task before it becomes idle, so an idle connection never holds locks.
/// One that cannot be cleaned up is discarded.
pub struct PooledConnection {
    // Always `Some` until `drop` hands the connection back to the pool.
    connection: Option<Connection>,
    shared: Arc<Shared>,
    // Released after `drop` has returned the connection, so a waiting task
    // finds it idle.
    lease: Option<Lease>,
}

impl PooledConnection {
    pub(crate) fn new(connection: Connection, shared: Arc<Shared>, lease: Lease) -> Self {
        Self {
            connection: Some(connection),
            shared,
            lease: Some(lease),
        }
    }
}

impl Deref for PooledConnection {
    type Target = Connection;

    fn deref(&self) -> &Connection {
        match &self.connection {
            Some(connection) => connection,
            None => unreachable!("the connection is only taken when dropped"),
        }
    }
}

impl DerefMut for PooledConnection {
    fn deref_mut(&mut self) -> &mut Connection {
        match &mut self.connection {
            Some(connection) => connection,
            None => unreachable!("the connection is only taken when dropped"),
        }
    }
}

impl Drop for PooledConnection {
    fn drop(&mut self) {
        let Some(mut connection) = self.connection.take() else {
            return;
        };
        let lease = self.lease.take();
        // `drop` cannot wait, so the clean-up runs in a task that keeps the
        // lease: the pool does not count the slot free until it is done.
        // Outside a runtime, the clean-up is left to the next checkout.
        if connection.recycle()
            && connection.needs_clean_up()
            && let Ok(runtime) = tokio::runtime::Handle::try_current()
        {
            let shared = Arc::clone(&self.shared);
            runtime.spawn(async move {
                match connection.clean_up().await {
                    Ok(()) => shared.pool.checkin(connection, Instant::now()),
                    Err(_) => shared.pool.discard(),
                }
                drop(lease);
            });
            return;
        }
        self.shared.pool.checkin(connection, Instant::now());
        drop(lease);
    }
}

impl fmt::Debug for PooledConnection {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PooledConnection")
            .finish_non_exhaustive()
    }
}
