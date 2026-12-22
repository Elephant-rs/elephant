use std::fmt;
use std::io;
use std::path::PathBuf;

use elephant::introspection::{IntrospectionError, SchemaJsonError};
use elephant::migration::MigrationError;
use elephant::{DatabaseError, Error};

use crate::args::ArgsError;
use crate::config::ConfigError;

/// Why a command failed. None of the messages contains the connection URL.
#[derive(Debug)]
pub enum CliError {
    Usage(ArgsError),
    Config(ConfigError),
    Elephant(Error),
    Migration(MigrationError),
    Introspection(IntrospectionError),
    SchemaJson {
        path: PathBuf,
        error: SchemaJsonError,
    },
    Io {
        path: PathBuf,
        error: io::Error,
    },
    /// The user declined a confirmation.
    Aborted(&'static str),
    /// Console statements failed while reading a script.
    StatementsFailed(usize),
}

impl CliError {
    pub fn exit_code(&self) -> u8 {
        match self {
            Self::Usage(_) => 2,
            _ => 1,
        }
    }
}

impl fmt::Display for CliError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Usage(error) => write!(formatter, "{error}\n\nRun `elephant --help` for usage."),
            Self::Config(error) => error.fmt(formatter),
            Self::Elephant(error) => write_elephant_error(formatter, error),
            Self::Migration(error) => {
                error.fmt(formatter)?;
                if let MigrationError::Script { source, .. } | MigrationError::Database(source) =
                    error
                    && let Some(database) = source.as_database_error()
                {
                    write_details(formatter, database)?;
                }
                Ok(())
            }
            Self::Introspection(error) => error.fmt(formatter),
            Self::SchemaJson { path, error } => write!(formatter, "{}: {error}", path.display()),
            Self::Io { path, error } => write!(formatter, "{}: {error}", path.display()),
            Self::Aborted(what) => write!(formatter, "{what} cancelled"),
            Self::StatementsFailed(count) => write!(
                formatter,
                "{count} {} failed",
                if *count == 1 {
                    "statement"
                } else {
                    "statements"
                }
            ),
        }
    }
}

fn write_elephant_error(formatter: &mut fmt::Formatter<'_>, error: &Error) -> fmt::Result {
    match error.as_database_error() {
        Some(database) => {
            write!(
                formatter,
                "{}: {} (SQLSTATE {})",
                database.severity(),
                database.message(),
                database.code()
            )?;
            write_details(formatter, database)
        }
        None => write!(formatter, "{error}"),
    }
}

fn write_details(formatter: &mut fmt::Formatter<'_>, error: &DatabaseError) -> fmt::Result {
    if let Some(detail) = error.detail() {
        write!(formatter, "\nDETAIL: {detail}")?;
    }
    if let Some(hint) = error.hint() {
        write!(formatter, "\nHINT: {hint}")?;
    }
    Ok(())
}

macro_rules! from_error {
    ($($variant:ident($type:ty)),+ $(,)?) => {
        $(
            impl From<$type> for CliError {
                fn from(error: $type) -> Self {
                    Self::$variant(error)
                }
            }
        )+
    };
}

from_error!(
    Usage(ArgsError),
    Config(ConfigError),
    Elephant(Error),
    Migration(MigrationError),
    Introspection(IntrospectionError),
);
