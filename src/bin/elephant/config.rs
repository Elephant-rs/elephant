//! Connection and project settings: command-line options first, then the
//! environment, then `elephant.toml` in the current directory.
//!
//! No `.env` file is read: a tool that loads one implicitly can connect
//! somewhere the user did not expect. Export the variables instead.

use std::fmt;
use std::path::PathBuf;

use crate::args::Options;

pub const CONFIG_FILE: &str = "elephant.toml";
pub const DATABASE_URL_VARIABLE: &str = "DATABASE_URL";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    /// Never printed: it may hold a password.
    pub database_url: Option<String>,
    pub migrations: PathBuf,
    /// The migration control table, when not Elephant's default.
    pub migrations_table: Option<String>,
    pub declared: Option<PathBuf>,
    pub schemas: Vec<String>,
}

/// A problem with `elephant.toml`. Messages name the line, never a value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConfigError(String);

impl fmt::Display for ConfigError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl Config {
    /// `environment` reads a variable, and `file` is the contents of
    /// `elephant.toml` when it exists.
    pub fn resolve(
        options: &Options,
        environment: impl Fn(&str) -> Option<String>,
        file: Option<&str>,
    ) -> Result<Self, ConfigError> {
        let file = match file {
            Some(text) => parse_file(text)?,
            None => FileSettings::default(),
        };
        let schemas = if !options.schemas.is_empty() {
            options.schemas.clone()
        } else if let Some(schemas) = file.schemas {
            schemas
        } else {
            vec!["public".to_owned()]
        };
        Ok(Self {
            database_url: options
                .database_url
                .clone()
                .or_else(|| environment(DATABASE_URL_VARIABLE).filter(|url| !url.is_empty()))
                .or(file.database_url),
            migrations: options
                .migrations
                .clone()
                .or(file.migrations)
                .unwrap_or_else(|| PathBuf::from("migrations")),
            migrations_table: file.migrations_table,
            declared: options.declared.clone().or(file.declared),
            schemas,
        })
    }

    pub fn require_database_url(&self) -> Result<&str, ConfigError> {
        self.database_url.as_deref().ok_or_else(|| {
            ConfigError(format!(
                "no database URL: pass --database-url, set {DATABASE_URL_VARIABLE} or add database_url to {CONFIG_FILE}"
            ))
        })
    }

    pub fn require_declared(&self) -> Result<&PathBuf, ConfigError> {
        self.declared.as_ref().ok_or_else(|| {
            ConfigError(format!(
                "no declared schema: pass --declared or add declared_schema to {CONFIG_FILE}"
            ))
        })
    }
}

#[derive(Default)]
struct FileSettings {
    database_url: Option<String>,
    migrations: Option<PathBuf>,
    migrations_table: Option<String>,
    declared: Option<PathBuf>,
    schemas: Option<Vec<String>>,
}

/// The TOML subset of `elephant.toml`: `key = "value"` lines, blank lines
/// and `#` comments.
fn parse_file(text: &str) -> Result<FileSettings, ConfigError> {
    let mut settings = FileSettings::default();
    for (index, line) in text.lines().enumerate() {
        let number = index + 1;
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let invalid = || ConfigError(format!("{CONFIG_FILE}:{number}: expected key = \"value\""));
        let (key, value) = line.split_once('=').ok_or_else(invalid)?;
        let value = string_value(value.trim()).ok_or_else(invalid)?;
        match key.trim() {
            "database_url" => settings.database_url = Some(value),
            "migrations" => settings.migrations = Some(PathBuf::from(value)),
            "migrations_table" => settings.migrations_table = Some(value),
            "declared_schema" => settings.declared = Some(PathBuf::from(value)),
            "schemas" => {
                settings.schemas = Some(
                    value
                        .split(',')
                        .map(str::trim)
                        .filter(|schema| !schema.is_empty())
                        .map(str::to_owned)
                        .collect(),
                );
            }
            other => {
                return Err(ConfigError(format!(
                    "{CONFIG_FILE}:{number}: unknown key `{other}`; expected database_url, migrations, migrations_table, declared_schema or schemas"
                )));
            }
        }
    }
    Ok(settings)
}

/// A basic TOML string, `"..."` with `\"` and `\\` escapes, optionally
/// followed by a comment.
fn string_value(text: &str) -> Option<String> {
    let mut characters = text.strip_prefix('"')?.chars();
    let mut value = String::new();
    loop {
        match characters.next()? {
            '"' => break,
            '\\' => match characters.next()? {
                '"' => value.push('"'),
                '\\' => value.push('\\'),
                _ => return None,
            },
            other => value.push(other),
        }
    }
    let rest = characters.as_str().trim();
    (rest.is_empty() || rest.starts_with('#')).then_some(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn environment(url: Option<&str>) -> impl Fn(&str) -> Option<String> {
        let url = url.map(str::to_owned);
        move |name| {
            (name == DATABASE_URL_VARIABLE)
                .then(|| url.clone())
                .flatten()
        }
    }

    const FILE: &str = "# project settings\n\
        database_url = \"postgres://file@h/db\" # the shared database\n\
        migrations = \"db/migrations\"\n\
        migrations_table = \"schema_history\"\n\
        declared_schema = \"target/schema.json\"\n\
        schemas = \"public, audit\"\n";

    #[test]
    fn the_option_wins_then_the_environment_then_the_file() {
        let with_option = Options {
            database_url: Some("postgres://option@h/db".to_owned()),
            ..Options::default()
        };
        let resolve =
            |options: &Options, url| Config::resolve(options, environment(url), Some(FILE));

        let config = resolve(&with_option, Some("postgres://env@h/db")).unwrap();
        assert_eq!(
            config.database_url.as_deref(),
            Some("postgres://option@h/db")
        );
        let config = resolve(&Options::default(), Some("postgres://env@h/db")).unwrap();
        assert_eq!(config.database_url.as_deref(), Some("postgres://env@h/db"));
        let config = resolve(&Options::default(), Some("")).unwrap();
        assert_eq!(config.database_url.as_deref(), Some("postgres://file@h/db"));
        assert_eq!(config.migrations, PathBuf::from("db/migrations"));
        assert_eq!(config.migrations_table.as_deref(), Some("schema_history"));
        assert_eq!(config.declared, Some(PathBuf::from("target/schema.json")));
        assert_eq!(config.schemas, ["public", "audit"]);

        let defaults = Config::resolve(&Options::default(), environment(None), None).unwrap();
        assert_eq!(defaults.database_url, None);
        assert_eq!(defaults.migrations, PathBuf::from("migrations"));
        assert_eq!(defaults.schemas, ["public"]);
        assert!(defaults.require_database_url().is_err());
    }

    #[test]
    fn file_errors_name_the_line_but_not_the_value() {
        for (text, message) in [
            (
                "database_url = postgres://u:secret@h",
                "elephant.toml:1: expected key = \"value\"",
            ),
            (
                "\n\npassword = \"secret\"",
                "elephant.toml:3: unknown key `password`; expected database_url, migrations, migrations_table, declared_schema or schemas",
            ),
            (
                "migrations = \"a\" trailing",
                "elephant.toml:1: expected key = \"value\"",
            ),
            ("schemas", "elephant.toml:1: expected key = \"value\""),
        ] {
            let error =
                Config::resolve(&Options::default(), environment(None), Some(text)).unwrap_err();
            assert_eq!(error.to_string(), message);
            assert!(!error.to_string().contains("secret"));
        }
    }

    #[test]
    fn strings_take_escapes() {
        assert_eq!(string_value(r#""a\"b\\c""#), Some("a\"b\\c".to_owned()));
        assert_eq!(string_value(r#""bad \n""#), None);
        assert_eq!(string_value("\"open"), None);
    }
}
