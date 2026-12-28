//! Applies and reverts migrations, recorded in a control table.

use std::time::{Duration, Instant};

use super::error::MigrationError;
use super::script::{runs_in_transaction, statements};
use super::source::{Migration, Migrations};
use crate::client::Connection;
use crate::crypto::sha256;
use crate::decode::Row;
use crate::error::Error;
use crate::postgres::push_identifier;
use crate::query::RawQuery;
use crate::schema::Identifier;

/// The default control table.
pub const DEFAULT_TABLE: &str = "elephant_migrations";

/// How long a run waits between attempts to take the migration lock.
const LOCK_RETRY_INTERVAL: Duration = Duration::from_millis(100);

/// A migration recorded in the control table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppliedMigration {
    pub version: i64,
    pub name: String,
    pub checksum: String,
    /// When it was applied, in UTC, as `2026-12-20T12:00:00Z`.
    pub applied_at: String,
    pub duration_ms: i64,
}

/// A migration that `run` applied or `revert` reverted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ran {
    pub version: i64,
    pub name: String,
    pub duration: Duration,
}

/// What `run` did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunReport {
    pub applied: Vec<Ran>,
    /// Migrations recorded as applied whose files no longer exist. They are
    /// reported, not reverted.
    pub missing: Vec<AppliedMigration>,
}

/// The state of every migration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MigrationStatus {
    /// Applied migrations whose files exist and are unchanged.
    pub applied: Vec<AppliedMigration>,
    /// Migrations not applied yet, in the order `run` applies them.
    pub pending: Vec<Migration>,
    /// Applied migrations whose files no longer exist.
    pub missing: Vec<AppliedMigration>,
    /// Applied migrations whose `up.sql` changed since.
    pub changed: Vec<AppliedMigration>,
}

/// Runs migrations against a database.
///
/// The control table (`elephant_migrations` by default) records each
/// applied migration's version, name, checksum, time and duration. `run`
/// and `revert` hold a session advisory lock while they work, so
/// concurrent runs wait for each other; the lock key is derived from the
/// control table's name. A waiting run retries the lock every 100 ms
/// rather than blocking in a statement, so it never deadlocks with a
/// `CREATE INDEX CONCURRENTLY` in the run holding the lock.
///
/// Each script runs in its own transaction, together with its record in
/// the control table, unless its first line is
/// [`NO_TRANSACTION_MARKER`](super::NO_TRANSACTION_MARKER). Such a script
/// is sent one statement at a time, outside a transaction, and is
/// recorded after its last statement succeeds.
#[derive(Clone, Debug)]
pub struct Migrator {
    migrations: Migrations,
    table: String,
    lock_timeout: Option<Duration>,
}

impl Migrator {
    pub fn new(migrations: Migrations) -> Self {
        Self {
            migrations,
            table: DEFAULT_TABLE.to_owned(),
            lock_timeout: None,
        }
    }

    /// Uses another control table, in the session's `search_path`.
    pub fn table(mut self, name: impl Into<String>) -> Self {
        self.table = name.into();
        self
    }

    /// Gives up with [`MigrationError::LockTimeout`] when another run holds
    /// the lock for longer than `timeout`. Without it a run waits as long
    /// as the other one takes; the lock is released when that session
    /// ends, even if its process dies.
    pub fn lock_timeout(mut self, timeout: Duration) -> Self {
        self.lock_timeout = Some(timeout);
        self
    }

    pub fn migrations(&self) -> &Migrations {
        &self.migrations
    }

    /// The advisory lock key `run` and `revert` hold.
    pub fn lock_key(&self) -> i64 {
        let digest = sha256(format!("elephant migrations: {}", self.table).as_bytes());
        let mut key = [0; 8];
        key.copy_from_slice(&digest[..8]);
        i64::from_be_bytes(key)
    }

    /// Compares the files with the control table, without changing
    /// anything.
    pub async fn status(
        &self,
        connection: &mut Connection,
    ) -> Result<MigrationStatus, MigrationError> {
        let exists: bool = RawQuery::new("SELECT to_regclass($1) IS NOT NULL".to_owned())
            .bind(self.quoted_table())
            .one(&mut *connection)
            .await?
            .get(0)
            .map_err(Error::from)?;
        let recorded = if exists {
            self.recorded(connection).await?
        } else {
            Vec::new()
        };
        let mut status = MigrationStatus {
            applied: Vec::new(),
            pending: Vec::new(),
            missing: Vec::new(),
            changed: Vec::new(),
        };
        for applied in recorded {
            match self.migrations.get(applied.version) {
                None => status.missing.push(applied),
                Some(migration) if migration.checksum() != applied.checksum => {
                    status.changed.push(applied);
                }
                Some(_) => status.applied.push(applied),
            }
        }
        status.pending = self
            .migrations
            .iter()
            .filter(|migration| {
                !status
                    .applied
                    .iter()
                    .chain(&status.changed)
                    .any(|applied| applied.version == migration.version())
            })
            .cloned()
            .collect();
        Ok(status)
    }

    /// Applies every pending migration in version order. Fails before
    /// applying anything if an applied migration's `up.sql` changed.
    pub async fn run(&self, connection: &mut Connection) -> Result<RunReport, MigrationError> {
        let key = self.lock_key();
        lock(connection, key, self.lock_timeout).await?;
        let result = self.run_locked(connection).await;
        let unlocked = connection.advisory_unlock(key).await;
        let report = result?;
        unlocked?;
        Ok(report)
    }

    /// Reverts the last `count` applied migrations, newest first, with
    /// their `down.sql`. Fails before reverting anything if one of them has
    /// no `down.sql`, no files or a changed `up.sql`.
    pub async fn revert(
        &self,
        connection: &mut Connection,
        count: usize,
    ) -> Result<Vec<Ran>, MigrationError> {
        let key = self.lock_key();
        lock(connection, key, self.lock_timeout).await?;
        let result = self.revert_locked(connection, count).await;
        let unlocked = connection.advisory_unlock(key).await;
        let reverted = result?;
        unlocked?;
        Ok(reverted)
    }

    async fn run_locked(&self, connection: &mut Connection) -> Result<RunReport, MigrationError> {
        self.create_table(connection).await?;
        let recorded = self.recorded(connection).await?;
        let mut missing = Vec::new();
        for applied in &recorded {
            match self.migrations.get(applied.version) {
                None => missing.push(applied.clone()),
                Some(migration) => check_unchanged(migration, applied)?,
            }
        }

        let mut ran = Vec::new();
        for migration in self.migrations.iter() {
            if recorded
                .iter()
                .any(|applied| applied.version == migration.version())
            {
                continue;
            }
            let script = format!("{}/up.sql", migration.id());
            let started = Instant::now();
            let record = RawQuery::new(format!(
                "INSERT INTO {} (version, name, checksum, duration_ms) VALUES ($1, $2, $3, $4)",
                self.quoted_table()
            ))
            .bind(migration.version())
            .bind(migration.name().to_owned())
            .bind(migration.checksum().to_owned());
            let in_transaction = migration.up_in_transaction();
            if in_transaction {
                let mut transaction = connection.transaction().await?;
                if let Err(source) = transaction
                    .connection()
                    .execute_script(migration.up())
                    .await
                {
                    // The script's error is what matters; a failed rollback
                    // leaves the connection to be discarded.
                    let _ = transaction.rollback().await;
                    return Err(script_error(script, true, source));
                }
                let duration = started.elapsed();
                record
                    .bind(milliseconds(duration))
                    .execute(&mut transaction)
                    .await?;
                transaction.commit().await?;
                ran.push(ran_migration(migration, duration));
            } else {
                for statement in statements(migration.up()) {
                    connection
                        .execute_script(statement)
                        .await
                        .map_err(|source| script_error(script.clone(), false, source))?;
                }
                let duration = started.elapsed();
                record
                    .bind(milliseconds(duration))
                    .execute(&mut *connection)
                    .await?;
                ran.push(ran_migration(migration, duration));
            }
        }
        Ok(RunReport {
            applied: ran,
            missing,
        })
    }

    async fn revert_locked(
        &self,
        connection: &mut Connection,
        count: usize,
    ) -> Result<Vec<Ran>, MigrationError> {
        self.create_table(connection).await?;
        let recorded = self.recorded(connection).await?;
        let mut targets = Vec::new();
        for applied in recorded.iter().rev().take(count) {
            let migration = self.migrations.get(applied.version).ok_or_else(|| {
                MigrationError::MissingMigration {
                    version: applied.version,
                    name: applied.name.clone(),
                }
            })?;
            check_unchanged(migration, applied)?;
            let down = migration
                .down()
                .ok_or_else(|| MigrationError::Irreversible {
                    version: migration.version(),
                    name: migration.name().to_owned(),
                })?;
            targets.push((migration, down));
        }

        let mut reverted = Vec::new();
        for (migration, down) in targets {
            let script = format!("{}/down.sql", migration.id());
            let started = Instant::now();
            let forget = RawQuery::new(format!(
                "DELETE FROM {} WHERE version = $1",
                self.quoted_table()
            ))
            .bind(migration.version());
            if runs_in_transaction(down) {
                let mut transaction = connection.transaction().await?;
                if let Err(source) = transaction.connection().execute_script(down).await {
                    let _ = transaction.rollback().await;
                    return Err(script_error(script, true, source));
                }
                forget.execute(&mut transaction).await?;
                transaction.commit().await?;
            } else {
                for statement in statements(down) {
                    connection
                        .execute_script(statement)
                        .await
                        .map_err(|source| script_error(script.clone(), false, source))?;
                }
                forget.execute(&mut *connection).await?;
            }
            reverted.push(ran_migration(migration, started.elapsed()));
        }
        Ok(reverted)
    }

    async fn create_table(&self, connection: &mut Connection) -> Result<(), Error> {
        connection
            .execute_script(&format!(
                "CREATE TABLE IF NOT EXISTS {} (\
                 version bigint PRIMARY KEY, \
                 name text NOT NULL, \
                 checksum text NOT NULL, \
                 applied_at timestamptz NOT NULL DEFAULT now(), \
                 duration_ms bigint NOT NULL)",
                self.quoted_table()
            ))
            .await
    }

    async fn recorded(&self, connection: &mut Connection) -> Result<Vec<AppliedMigration>, Error> {
        let rows = RawQuery::new(format!(
            "SELECT version, name, checksum, \
             to_char(applied_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"'), duration_ms \
             FROM {} ORDER BY version",
            self.quoted_table()
        ))
        .all(connection)
        .await?;
        rows.iter().map(applied_migration).collect()
    }

    fn quoted_table(&self) -> String {
        let mut sql = String::new();
        push_identifier(&mut sql, &Identifier::new(self.table.as_str()));
        sql
    }
}

fn applied_migration(row: &Row) -> Result<AppliedMigration, Error> {
    Ok(AppliedMigration {
        version: row.get(0)?,
        name: row.get(1)?,
        checksum: row.get(2)?,
        applied_at: row.get(3)?,
        duration_ms: row.get(4)?,
    })
}

fn check_unchanged(
    migration: &Migration,
    applied: &AppliedMigration,
) -> Result<(), MigrationError> {
    if migration.checksum() == applied.checksum {
        return Ok(());
    }
    Err(MigrationError::ChecksumMismatch {
        version: applied.version,
        name: applied.name.clone(),
        applied: applied.checksum.clone(),
        current: migration.checksum().to_owned(),
    })
}

fn script_error(script: String, in_transaction: bool, source: Error) -> MigrationError {
    MigrationError::Script {
        script,
        in_transaction,
        source,
    }
}

fn ran_migration(migration: &Migration, duration: Duration) -> Ran {
    Ran {
        version: migration.version(),
        name: migration.name().to_owned(),
        duration,
    }
}

/// Waits for the session advisory lock `key` by retrying
/// `pg_try_advisory_lock` instead of blocking in `pg_advisory_lock`.
///
/// A session blocked in `pg_advisory_lock` is inside a statement, and
/// `CREATE INDEX CONCURRENTLY` in the run holding the lock waits for every
/// such statement to finish: PostgreSQL would detect the cycle and fail one
/// of them with `deadlock_detected` (40P01). Between attempts this session
/// runs nothing, so it never blocks an index being built.
async fn lock(
    connection: &mut Connection,
    key: i64,
    timeout: Option<Duration>,
) -> Result<(), MigrationError> {
    let started = Instant::now();
    while !connection.try_advisory_lock(key).await? {
        let waited = started.elapsed();
        if timeout.is_some_and(|timeout| waited >= timeout) {
            return Err(MigrationError::LockTimeout { waited });
        }
        tokio::time::sleep(LOCK_RETRY_INTERVAL).await;
    }
    Ok(())
}

fn milliseconds(duration: Duration) -> i64 {
    i64::try_from(duration.as_millis()).unwrap_or(i64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lock_key_depends_on_the_control_table() {
        let migrator = Migrator::new(Migrations::default());
        assert_eq!(migrator.lock_key(), migrator.lock_key());
        assert_ne!(
            migrator.lock_key(),
            Migrator::new(Migrations::default())
                .table("other")
                .lock_key()
        );
        assert_eq!(migrator.quoted_table(), "\"elephant_migrations\"");
    }
}
