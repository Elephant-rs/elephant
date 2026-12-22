//! Migrations as read from files or embedded in the binary.

use std::fs;
use std::path::{Path, PathBuf};

use super::error::MigrationError;
use super::script::runs_in_transaction;
use crate::crypto::{hex, sha256};

/// One migration: a version, a name, an `up.sql` and an optional
/// `down.sql`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Migration {
    version: i64,
    name: String,
    up: String,
    down: Option<String>,
    checksum: String,
}

impl Migration {
    pub fn new(
        version: i64,
        name: impl Into<String>,
        up: impl Into<String>,
        down: Option<String>,
    ) -> Self {
        let up = up.into();
        Self {
            version,
            name: name.into(),
            checksum: checksum(&up),
            up,
            down,
        }
    }

    pub fn version(&self) -> i64 {
        self.version
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn up(&self) -> &str {
        &self.up
    }

    pub fn down(&self) -> Option<&str> {
        self.down.as_deref()
    }

    /// The hex SHA-256 of `up.sql`, recorded when the migration is applied.
    pub fn checksum(&self) -> &str {
        &self.checksum
    }

    /// `<version>_<name>`, the migration's directory name.
    pub fn id(&self) -> String {
        format!("{}_{}", self.version, self.name)
    }

    pub(crate) fn up_in_transaction(&self) -> bool {
        runs_in_transaction(&self.up)
    }
}

/// The SHA-256 of a script, in hex. Line endings count: a file converted
/// between LF and CRLF has a different checksum.
pub(crate) fn checksum(sql: &str) -> String {
    hex(&sha256(sql.as_bytes()))
}

/// The migrations of an application, sorted by version.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Migrations {
    migrations: Vec<Migration>,
}

impl Migrations {
    /// Sorts the migrations by version; versions must be unique.
    pub fn new(mut migrations: Vec<Migration>) -> Result<Self, MigrationError> {
        migrations.sort_by_key(Migration::version);
        if let Some(pair) = migrations
            .windows(2)
            .find(|pair| pair[0].version == pair[1].version)
        {
            return Err(MigrationError::DuplicateVersion {
                version: pair[0].version,
            });
        }
        Ok(Self { migrations })
    }

    /// Reads every `<version>_<name>/` directory of `directory`, each with
    /// an `up.sql` and an optional `down.sql`. Files and hidden entries in
    /// `directory` are ignored.
    pub fn from_directory(directory: impl AsRef<Path>) -> Result<Self, MigrationError> {
        let directory = directory.as_ref();
        let entries = fs::read_dir(directory).map_err(|source| io_error(directory, source))?;
        let mut migrations = Vec::new();
        for entry in entries {
            let entry = entry.map_err(|source| io_error(directory, source))?;
            let path = entry.path();
            let file_name = entry.file_name();
            let Some(file_name) = file_name.to_str() else {
                return Err(MigrationError::InvalidName { path });
            };
            if file_name.starts_with('.') || !path.is_dir() {
                continue;
            }
            let (version, name) = parse_directory_name(file_name)
                .ok_or(MigrationError::InvalidName { path: path.clone() })?;
            let up_path = path.join("up.sql");
            if !up_path.is_file() {
                return Err(MigrationError::MissingUpScript { path });
            }
            let up = read(&up_path)?;
            let down_path = path.join("down.sql");
            let down = if down_path.is_file() {
                Some(read(&down_path)?)
            } else {
                None
            };
            migrations.push(Migration::new(version, name, up, down));
        }
        Self::new(migrations)
    }

    pub fn iter(&self) -> impl Iterator<Item = &Migration> {
        self.migrations.iter()
    }

    pub fn len(&self) -> usize {
        self.migrations.len()
    }

    pub fn is_empty(&self) -> bool {
        self.migrations.is_empty()
    }

    pub fn get(&self, version: i64) -> Option<&Migration> {
        self.migrations
            .binary_search_by_key(&version, Migration::version)
            .ok()
            .map(|index| &self.migrations[index])
    }

    /// The migrations `embed_migrations!` read at compile time, already
    /// sorted and checked.
    #[doc(hidden)]
    pub fn embedded(migrations: &[(i64, &str, &str, Option<&str>)]) -> Self {
        Self {
            migrations: migrations
                .iter()
                .map(|(version, name, up, down)| {
                    Migration::new(*version, *name, *up, down.map(str::to_owned))
                })
                .collect(),
        }
    }
}

/// `20261220120000_create_users` is version 20261220120000, named
/// `create_users`.
pub(crate) fn parse_directory_name(name: &str) -> Option<(i64, &str)> {
    let (version, name) = name.split_once('_')?;
    let valid_version = !version.is_empty() && version.bytes().all(|byte| byte.is_ascii_digit());
    if !valid_version || name.is_empty() {
        return None;
    }
    Some((version.parse().ok()?, name))
}

fn read(path: &Path) -> Result<String, MigrationError> {
    fs::read_to_string(path).map_err(|source| io_error(path, source))
}

fn io_error(path: &Path, source: std::io::Error) -> MigrationError {
    MigrationError::Io {
        path: PathBuf::from(path),
        source,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn directory_names_hold_version_and_name() {
        assert_eq!(
            parse_directory_name("20261220120000_create_users"),
            Some((20261220120000, "create_users"))
        );
        assert_eq!(parse_directory_name("1_a_b"), Some((1, "a_b")));
        for invalid in [
            "create_users",
            "_x",
            "12_",
            "12",
            "1a_x",
            "99999999999999999999_x",
        ] {
            assert_eq!(parse_directory_name(invalid), None, "{invalid}");
        }
    }

    #[test]
    fn migrations_are_sorted_and_versions_unique() {
        let migrations = Migrations::new(vec![
            Migration::new(2, "b", "SELECT 2", None),
            Migration::new(1, "a", "SELECT 1", None),
        ])
        .map(|migrations| {
            migrations
                .iter()
                .map(Migration::version)
                .collect::<Vec<_>>()
        });
        assert_eq!(migrations.ok(), Some(vec![1, 2]));

        let duplicate = Migrations::new(vec![
            Migration::new(1, "a", "SELECT 1", None),
            Migration::new(1, "b", "SELECT 2", None),
        ]);
        assert!(matches!(
            duplicate,
            Err(MigrationError::DuplicateVersion { version: 1 })
        ));
    }

    #[test]
    fn the_checksum_is_the_sha256_of_up() {
        let migration = Migration::new(1, "a", "abc", None);
        assert_eq!(
            migration.checksum(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_ne!(checksum("SELECT 1;\n"), checksum("SELECT 1;\r\n"));
    }
}
