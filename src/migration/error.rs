use std::error::Error as StdError;
use std::fmt;
use std::io;
use std::path::PathBuf;
use std::time::Duration;

use crate::error::Error;
use crate::introspection::DdlError;

/// A failure reading, running or generating migrations.
#[derive(Debug)]
#[non_exhaustive]
pub enum MigrationError {
    /// A migration file or directory could not be read or written.
    Io { path: PathBuf, source: io::Error },
    /// A migration directory is not named `<version>_<name>`.
    InvalidName { path: PathBuf },
    /// A migration directory has no `up.sql`.
    MissingUpScript { path: PathBuf },
    /// Two migrations share a version.
    DuplicateVersion { version: i64 },
    /// An applied migration's `up.sql` changed since it was applied.
    ChecksumMismatch {
        version: i64,
        name: String,
        applied: String,
        current: String,
    },
    /// A migration to revert has no `down.sql`.
    Irreversible { version: i64, name: String },
    /// A migration to revert is recorded as applied but has no files.
    MissingMigration { version: i64, name: String },
    /// A script failed. `script` names it, such as
    /// `20261220120000_create_users/up.sql`. A script that ran in a
    /// transaction left nothing behind; one marked to run outside a
    /// transaction may have applied its earlier statements.
    Script {
        script: String,
        in_transaction: bool,
        source: Error,
    },
    /// Another run held the migration lock for longer than
    /// [`Migrator::lock_timeout`](super::Migrator::lock_timeout).
    LockTimeout { waited: Duration },
    /// Locking, the control table or recording a migration failed.
    Database(Error),
    /// The schema diff has a change with no DDL.
    Ddl(DdlError),
}

impl fmt::Display for MigrationError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { path, source } => write!(formatter, "{}: {source}", path.display()),
            Self::InvalidName { path } => write!(
                formatter,
                "{}: a migration directory must be named <version>_<name>, such as 20261220120000_create_users",
                path.display()
            ),
            Self::MissingUpScript { path } => {
                write!(formatter, "{}: migration has no up.sql", path.display())
            }
            Self::DuplicateVersion { version } => {
                write!(formatter, "more than one migration has version {version}")
            }
            Self::ChecksumMismatch {
                version,
                name,
                applied,
                current,
            } => write!(
                formatter,
                "migration {version}_{name} changed after it was applied (applied checksum {applied}, file checksum {current}); write a new migration instead of editing an applied one"
            ),
            Self::Irreversible { version, name } => {
                write!(
                    formatter,
                    "migration {version}_{name} has no down.sql and cannot be reverted"
                )
            }
            Self::MissingMigration { version, name } => write!(
                formatter,
                "migration {version}_{name} is applied but its files are missing"
            ),
            Self::Script {
                script,
                in_transaction,
                source,
            } => {
                write!(formatter, "{script} failed: {source}")?;
                if !*in_transaction {
                    formatter.write_str(
                        " (it ran outside a transaction: earlier statements may be applied)",
                    )?;
                }
                Ok(())
            }
            Self::LockTimeout { waited } => write!(
                formatter,
                "another migration run held the lock for more than {} ms",
                waited.as_millis()
            ),
            Self::Database(error) => error.fmt(formatter),
            Self::Ddl(error) => error.fmt(formatter),
        }
    }
}

impl StdError for MigrationError {
    fn source(&self) -> Option<&(dyn StdError + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            Self::Script { source, .. } | Self::Database(source) => Some(source),
            Self::Ddl(error) => Some(error),
            _ => None,
        }
    }
}

impl From<Error> for MigrationError {
    fn from(error: Error) -> Self {
        Self::Database(error)
    }
}

impl From<DdlError> for MigrationError {
    fn from(error: DdlError) -> Self {
        Self::Ddl(error)
    }
}
