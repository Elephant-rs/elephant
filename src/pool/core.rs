//! The pool's bookkeeping, independent of how connections are opened.
//!
//! Synchronization: tasks share the pool, so its state is shared. Two
//! primitives cover it, each with one job:
//!
//! * a `tokio::sync::Semaphore` with one permit per allowed connection
//!   decides who may hold a connection. It queues waiters in FIFO order,
//!   which makes acquisition fair, and its `close` wakes every waiter;
//! * a `std::sync::Mutex` guards the idle queue and the connection count.
//!   It is only held for short, synchronous updates, never across an
//!   `.await`, so a blocking mutex is correct and cheaper than an async one.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Instant;

use tokio::sync::{OwnedSemaphorePermit, Semaphore};

use super::{PoolError, PoolOptions};

/// What the pool needs to know about a connection.
///
/// The pool holds `Connection`s; tests use a stand-in so that the state
/// machine can be checked without a server.
pub(crate) trait Pooled {
    fn created_at(&self) -> Instant;

    /// Prepares the connection for another caller, or reports that it is
    /// broken and must be discarded.
    fn recycle(&mut self) -> bool;
}

pub(crate) struct PoolCore<C> {
    options: PoolOptions,
    permits: Arc<Semaphore>,
    state: Mutex<State<C>>,
}

struct State<C> {
    idle: VecDeque<Idle<C>>,
    /// Open connections, idle or in use, plus those being opened.
    size: usize,
    closed: bool,
}

struct Idle<C> {
    connection: C,
    since: Instant,
}

/// The right to hold one connection. Released when dropped.
pub(crate) struct Lease {
    _permit: OwnedSemaphorePermit,
}

/// The outcome of a checkout.
pub(crate) enum Checkout<C> {
    /// An idle connection, ready for use.
    Reuse(C),
    /// No idle connection: the caller must open one, and report a failure
    /// with `abandon_open`. The slot is already counted in the pool size.
    Open,
}

impl<C: Pooled> PoolCore<C> {
    pub(crate) fn new(options: PoolOptions) -> Self {
        Self {
            options,
            permits: Arc::new(Semaphore::new(options.max_connections)),
            state: Mutex::new(State {
                idle: VecDeque::new(),
                size: 0,
                closed: false,
            }),
        }
    }

    pub(crate) fn options(&self) -> &PoolOptions {
        &self.options
    }

    pub(crate) async fn checkout(&self) -> Result<(Lease, Checkout<C>), PoolError> {
        let acquire = Arc::clone(&self.permits).acquire_owned();
        let permit = match tokio::time::timeout(self.options.acquire_timeout, acquire).await {
            Ok(Ok(permit)) => permit,
            Ok(Err(_)) => return Err(PoolError::Closed),
            Err(_) => {
                return Err(PoolError::AcquireTimeout {
                    timeout: self.options.acquire_timeout,
                });
            }
        };
        let lease = Lease { _permit: permit };
        Ok((lease, self.take_idle(Instant::now())?))
    }

    fn take_idle(&self, now: Instant) -> Result<Checkout<C>, PoolError> {
        let mut state = self.lock();
        if state.closed {
            return Err(PoolError::Closed);
        }
        // Most recently used first: it is the least likely to have timed out.
        while let Some(mut idle) = state.idle.pop_back() {
            if !self.expired(&idle, state.size, now) && idle.connection.recycle() {
                return Ok(Checkout::Reuse(idle.connection));
            }
            state.size -= 1;
        }
        state.size += 1;
        Ok(Checkout::Open)
    }

    /// Releases a slot reserved by `Checkout::Open` whose connection could
    /// not be opened.
    pub(crate) fn abandon_open(&self) {
        self.lock().size -= 1;
    }

    /// Forgets a checked-out connection that was closed instead of being
    /// checked in.
    pub(crate) fn discard(&self) {
        self.lock().size -= 1;
    }

    /// Returns a connection to the pool, or discards it when it is broken,
    /// too old or the pool is closed. Call before dropping the lease, so the
    /// next waiter finds the connection.
    pub(crate) fn checkin(&self, mut connection: C, now: Instant) {
        let reusable = connection.recycle() && !self.too_old(&connection, now);
        let mut state = self.lock();
        if reusable && !state.closed {
            state.idle.push_back(Idle {
                connection,
                since: now,
            });
        } else {
            state.size -= 1;
        }
    }

    /// Adds a connection opened outside a checkout, such as one of the
    /// minimum connections opened at startup.
    pub(crate) fn add_idle(&self, connection: C, now: Instant) {
        let mut state = self.lock();
        state.size += 1;
        state.idle.push_back(Idle {
            connection,
            since: now,
        });
    }

    /// Stops all future checkouts, wakes every waiter with `Closed` and
    /// hands back the idle connections so they can be closed politely.
    /// Connections in use are discarded when they are checked in.
    pub(crate) fn close(&self) -> Vec<C> {
        self.permits.close();
        let mut state = self.lock();
        state.closed = true;
        let idle: Vec<C> = state.idle.drain(..).map(|idle| idle.connection).collect();
        state.size -= idle.len();
        idle
    }

    #[cfg(test)]
    fn counts(&self) -> (usize, usize) {
        let state = self.lock();
        (state.size, state.idle.len())
    }

    fn expired(&self, idle: &Idle<C>, size: usize, now: Instant) -> bool {
        if self.too_old(&idle.connection, now) {
            return true;
        }
        // The minimum connections are kept however long they stay idle.
        size > self.options.min_connections
            && self
                .options
                .idle_timeout
                .is_some_and(|timeout| now.saturating_duration_since(idle.since) >= timeout)
    }

    fn too_old(&self, connection: &C, now: Instant) -> bool {
        self.options.max_lifetime.is_some_and(|lifetime| {
            now.saturating_duration_since(connection.created_at()) >= lifetime
        })
    }

    fn lock(&self) -> MutexGuard<'_, State<C>> {
        // No code panics while holding the lock, so a poisoned state is
        // still consistent.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    struct FakeConnection {
        id: u32,
        created_at: Instant,
        broken: bool,
    }

    impl FakeConnection {
        fn new(id: u32) -> Self {
            Self {
                id,
                created_at: Instant::now(),
                broken: false,
            }
        }
    }

    impl Pooled for FakeConnection {
        fn created_at(&self) -> Instant {
            self.created_at
        }

        fn recycle(&mut self) -> bool {
            !self.broken
        }
    }

    fn pool(options: PoolOptions) -> PoolCore<FakeConnection> {
        PoolCore::new(options.acquire_timeout(Duration::from_millis(50)))
    }

    async fn check_out(pool: &PoolCore<FakeConnection>) -> (Lease, Checkout<FakeConnection>) {
        match pool.checkout().await {
            Ok(checkout) => checkout,
            Err(error) => panic!("checkout failed: {error}"),
        }
    }

    fn reused_id(checkout: &Checkout<FakeConnection>) -> Option<u32> {
        match checkout {
            Checkout::Reuse(connection) => Some(connection.id),
            Checkout::Open => None,
        }
    }

    #[tokio::test]
    async fn an_empty_pool_asks_for_a_new_connection_and_reuses_it_after_checkin() {
        let pool = pool(PoolOptions::new());
        let (lease, checkout) = check_out(&pool).await;
        assert_eq!(reused_id(&checkout), None);
        assert_eq!(pool.counts(), (1, 0));

        pool.checkin(FakeConnection::new(7), Instant::now());
        drop(lease);
        assert_eq!(pool.counts(), (1, 1));

        let (_lease, checkout) = check_out(&pool).await;
        assert_eq!(reused_id(&checkout), Some(7));
        assert_eq!(pool.counts(), (1, 0));
    }

    #[tokio::test]
    async fn checkout_times_out_when_every_connection_is_in_use() {
        let pool = pool(PoolOptions::new().max_connections(1));
        let _held = check_out(&pool).await;

        assert_eq!(
            pool.checkout().await.err(),
            Some(PoolError::AcquireTimeout {
                timeout: Duration::from_millis(50)
            })
        );
    }

    #[tokio::test]
    async fn a_released_lease_wakes_the_longest_waiting_task_first() {
        let pool = Arc::new(PoolCore::<FakeConnection>::new(
            PoolOptions::new()
                .max_connections(1)
                .acquire_timeout(Duration::from_secs(5)),
        ));
        let (lease, _) = check_out(&pool).await;
        let order = Arc::new(Mutex::new(Vec::new()));

        let mut waiters = Vec::new();
        for waiter in 0..3 {
            let pool = Arc::clone(&pool);
            let order = Arc::clone(&order);
            waiters.push(tokio::spawn(async move {
                let result = pool.checkout().await;
                if let Ok(mut log) = order.lock() {
                    log.push(waiter);
                }
                drop(result);
            }));
            // Let the waiter enqueue before the next one starts.
            tokio::task::yield_now().await;
        }

        pool.checkin(FakeConnection::new(1), Instant::now());
        drop(lease);
        for waiter in waiters {
            assert!(waiter.await.is_ok());
        }
        assert_eq!(
            *order.lock().unwrap_or_else(PoisonError::into_inner),
            vec![0, 1, 2]
        );
    }

    #[tokio::test]
    async fn broken_connections_are_discarded_on_checkin() {
        let pool = pool(PoolOptions::new());
        let (_lease, _) = check_out(&pool).await;
        let mut connection = FakeConnection::new(1);
        connection.broken = true;

        pool.checkin(connection, Instant::now());
        assert_eq!(pool.counts(), (0, 0));
    }

    #[tokio::test]
    async fn idle_connections_that_broke_are_replaced_on_checkout() {
        let pool = pool(PoolOptions::new());
        let mut connection = FakeConnection::new(1);
        connection.broken = true;
        pool.add_idle(connection, Instant::now());

        let (_lease, checkout) = check_out(&pool).await;
        assert_eq!(reused_id(&checkout), None);
        assert_eq!(pool.counts(), (1, 0));
    }

    #[test]
    fn idle_timeout_closes_connections_above_the_minimum_only() {
        let pool = pool(
            PoolOptions::new()
                .min_connections(1)
                .idle_timeout(Some(Duration::from_secs(60))),
        );
        let start = Instant::now();
        pool.add_idle(FakeConnection::new(1), start);
        pool.add_idle(FakeConnection::new(2), start);

        let later = start + Duration::from_secs(61);
        assert!(matches!(
            pool.take_idle(later),
            Ok(Checkout::Reuse(FakeConnection { id: 1, .. }))
        ));
        assert_eq!(pool.counts(), (1, 0));
    }

    #[test]
    fn connections_past_their_lifetime_are_replaced() {
        let pool = pool(PoolOptions::new().max_lifetime(Some(Duration::from_secs(60))));
        let connection = FakeConnection::new(1);
        let created = connection.created_at;
        pool.add_idle(connection, created);

        assert!(matches!(
            pool.take_idle(created + Duration::from_secs(60)),
            Ok(Checkout::Open)
        ));
        assert_eq!(pool.counts(), (1, 0));

        pool.checkin(FakeConnection::new(2), created + Duration::from_secs(120));
        assert_eq!(pool.counts(), (0, 0));
    }

    #[tokio::test]
    async fn closing_wakes_waiters_and_hands_back_idle_connections() {
        let pool = Arc::new(PoolCore::<FakeConnection>::new(
            PoolOptions::new()
                .max_connections(1)
                .acquire_timeout(Duration::from_secs(5)),
        ));
        pool.add_idle(FakeConnection::new(9), Instant::now());
        let (lease, _) = check_out(&pool).await;
        pool.add_idle(FakeConnection::new(10), Instant::now());

        let waiter = {
            let pool = Arc::clone(&pool);
            tokio::spawn(async move { pool.checkout().await.err() })
        };
        tokio::task::yield_now().await;

        let idle: Vec<u32> = pool.close().into_iter().map(|c| c.id).collect();
        assert_eq!(idle, vec![10]);
        assert_eq!(waiter.await.ok().flatten(), Some(PoolError::Closed));

        pool.checkin(FakeConnection::new(9), Instant::now());
        drop(lease);
        assert_eq!(pool.counts(), (0, 0));
        assert_eq!(pool.checkout().await.err(), Some(PoolError::Closed));
    }

    #[tokio::test]
    async fn a_failed_open_frees_its_slot() {
        let pool = pool(PoolOptions::new());
        let (lease, _) = check_out(&pool).await;
        pool.abandon_open();
        drop(lease);
        assert_eq!(pool.counts(), (0, 0));
    }
}
