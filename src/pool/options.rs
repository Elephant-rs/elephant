use std::time::Duration;

/// Sizing and timeouts of a connection pool.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PoolOptions {
    pub(crate) min_connections: usize,
    pub(crate) max_connections: usize,
    pub(crate) acquire_timeout: Duration,
    pub(crate) idle_timeout: Option<Duration>,
    pub(crate) max_lifetime: Option<Duration>,
}

impl Default for PoolOptions {
    fn default() -> Self {
        Self {
            min_connections: 0,
            max_connections: 10,
            acquire_timeout: Duration::from_secs(30),
            idle_timeout: Some(Duration::from_secs(10 * 60)),
            max_lifetime: Some(Duration::from_secs(30 * 60)),
        }
    }
}

impl PoolOptions {
    /// At most 10 connections, a 30 second acquire timeout, a 10 minute
    /// idle timeout and a 30 minute maximum lifetime.
    pub fn new() -> Self {
        Self::default()
    }

    /// Connections opened when the pool is created and kept through the
    /// idle timeout.
    pub fn min_connections(mut self, connections: usize) -> Self {
        self.min_connections = connections;
        self
    }

    pub fn max_connections(mut self, connections: usize) -> Self {
        self.max_connections = connections;
        self
    }

    /// How long `acquire` waits for a free connection.
    pub fn acquire_timeout(mut self, timeout: Duration) -> Self {
        self.acquire_timeout = timeout;
        self
    }

    /// How long a connection may stay unused before it is closed. `None`
    /// keeps idle connections open.
    pub fn idle_timeout(mut self, timeout: Option<Duration>) -> Self {
        self.idle_timeout = timeout;
        self
    }

    /// How long a connection may exist before it is replaced. `None` keeps
    /// connections for as long as they work.
    pub fn max_lifetime(mut self, lifetime: Option<Duration>) -> Self {
        self.max_lifetime = lifetime;
        self
    }

    pub(crate) fn validate(&self) -> Result<(), super::PoolError> {
        if self.max_connections == 0 {
            return Err(super::PoolError::InvalidOptions {
                reason: "max_connections must be at least 1",
            });
        }
        if self.min_connections > self.max_connections {
            return Err(super::PoolError::InvalidOptions {
                reason: "min_connections cannot exceed max_connections",
            });
        }
        Ok(())
    }
}
