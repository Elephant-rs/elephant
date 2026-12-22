//! Command-line arguments: only the documented subcommands and options.

use std::fmt;
use std::path::PathBuf;

pub const USAGE: &str = "\
Usage: elephant [options] <command>

Commands:
  migrate                     apply pending migrations
  migrate status              list applied, pending, changed and missing migrations
  migrate new <name>          create an empty migration with the current version
  migrate revert [N]          revert the last N migrations (default 1)
  migrate generate <name>     write a migration from the declared schema's diff
  schema pull                 print derive(Table) structs for the database's tables
                              (--format json prints Elephant's schema model)
  schema diff                 show the DDL between the database and the declared schema
  console                     open the Elephant Console

Options:
  --database-url <url>        connection URL (else DATABASE_URL, else elephant.toml)
  --migrations <dir>          migrations directory (default: migrations)
  --declared <file>           declared schema JSON (schema diff, migrate generate)
  --schema <name>             schema to read; repeat for more (default: public)
  --output <dir>              schema pull: write one <schema>.rs file per schema
  --format <table|json>       output format of commands that print data
  -y, --yes                   migrate revert: do not ask for confirmation
  -h, --help                  show this help
  -V, --version               show the version
";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    Migrate(Migrate),
    SchemaPull,
    SchemaDiff,
    Console,
    Help,
    Version,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Migrate {
    Run,
    Status,
    New { name: String },
    Revert { count: usize },
    Generate { name: String },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Format {
    #[default]
    Table,
    Json,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Options {
    pub database_url: Option<String>,
    pub migrations: Option<PathBuf>,
    pub declared: Option<PathBuf>,
    pub schemas: Vec<String>,
    pub output: Option<PathBuf>,
    pub format: Format,
    pub yes: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Invocation {
    pub command: Command,
    pub options: Options,
}

/// A usage error. Its message never contains option values, which may be
/// a connection URL with a password.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArgsError(String);

impl fmt::Display for ArgsError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl ArgsError {
    pub fn invalid_unicode() -> Self {
        error("arguments must be valid Unicode")
    }
}

fn error(message: impl Into<String>) -> ArgsError {
    ArgsError(message.into())
}

/// Parses the arguments after the program name. Options may come before or
/// after the command words, as `--name value` or `--name=value`.
pub fn parse(arguments: &[String]) -> Result<Invocation, ArgsError> {
    let mut options = Options::default();
    let mut words = Vec::new();
    let mut help = false;
    let mut version = false;
    let mut iter = arguments.iter();
    while let Some(argument) = iter.next() {
        if !argument.starts_with('-') || argument == "-" {
            words.push(argument.as_str());
            continue;
        }
        let (name, inline) = match argument.split_once('=') {
            Some((name, value)) => (name, Some(value.to_owned())),
            None => (argument.as_str(), None),
        };
        let mut value = |name: &str| {
            inline
                .clone()
                .or_else(|| iter.next().cloned())
                .ok_or_else(|| error(format!("{name} needs a value")))
        };
        match name {
            "--database-url" => options.database_url = Some(value(name)?),
            "--migrations" => options.migrations = Some(PathBuf::from(value(name)?)),
            "--declared" => options.declared = Some(PathBuf::from(value(name)?)),
            "--schema" => options.schemas.push(value(name)?),
            "--output" => options.output = Some(PathBuf::from(value(name)?)),
            "--format" => {
                options.format = match value(name)?.as_str() {
                    "table" => Format::Table,
                    "json" => Format::Json,
                    _ => return Err(error("--format must be table or json")),
                }
            }
            "-y" | "--yes" if inline.is_none() => options.yes = true,
            "-h" | "--help" if inline.is_none() => help = true,
            "-V" | "--version" if inline.is_none() => version = true,
            _ => return Err(error(format!("unknown option {name}"))),
        }
    }

    let command = if help {
        Command::Help
    } else if version {
        Command::Version
    } else {
        command(&words)?
    };
    check_options(&command, &options)?;
    Ok(Invocation { command, options })
}

fn command(words: &[&str]) -> Result<Command, ArgsError> {
    Ok(match words {
        [] | ["help"] => Command::Help,
        ["migrate"] => Command::Migrate(Migrate::Run),
        ["migrate", "status"] => Command::Migrate(Migrate::Status),
        ["migrate", "new", name] => Command::Migrate(Migrate::New {
            name: migration_name(name)?,
        }),
        ["migrate", "generate", name] => Command::Migrate(Migrate::Generate {
            name: migration_name(name)?,
        }),
        ["migrate", "revert"] => Command::Migrate(Migrate::Revert { count: 1 }),
        ["migrate", "revert", count] => Command::Migrate(Migrate::Revert {
            count: count
                .parse()
                .ok()
                .filter(|count| *count > 0)
                .ok_or_else(|| error("migrate revert takes a positive number of migrations"))?,
        }),
        ["migrate", "new" | "generate"] => {
            return Err(error("give the migration a name, such as create_users"));
        }
        ["schema", "pull"] => Command::SchemaPull,
        ["schema", "diff"] => Command::SchemaDiff,
        ["console"] => Command::Console,
        _ => return Err(error(format!("unknown command `{}`", words.join(" ")))),
    })
}

fn migration_name(name: &str) -> Result<String, ArgsError> {
    let valid = !name.is_empty()
        && name
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || character == '_');
    if valid {
        Ok(name.to_owned())
    } else {
        Err(error(
            "a migration name holds only letters, digits and underscores",
        ))
    }
}

/// Options that only make sense for some commands are refused elsewhere,
/// so a misplaced option is not silently ignored.
fn check_options(command: &Command, options: &Options) -> Result<(), ArgsError> {
    let revert = matches!(command, Command::Migrate(Migrate::Revert { .. }));
    let declared = matches!(
        command,
        Command::SchemaDiff | Command::Migrate(Migrate::Generate { .. })
    );
    if options.yes && !revert {
        return Err(error("--yes only applies to migrate revert"));
    }
    if options.declared.is_some() && !declared {
        return Err(error(
            "--declared only applies to schema diff and migrate generate",
        ));
    }
    if options.output.is_some() && *command != Command::SchemaPull {
        return Err(error("--output only applies to schema pull"));
    }
    if options.output.is_some() && options.format == Format::Json {
        return Err(error(
            "schema pull prints JSON to standard output; leave out --output",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(arguments: &str) -> Result<Invocation, ArgsError> {
        let arguments: Vec<String> = arguments.split_whitespace().map(str::to_owned).collect();
        parse(&arguments)
    }

    fn command_of(arguments: &str) -> Command {
        parsed(arguments)
            .map(|invocation| invocation.command)
            .unwrap_or(Command::Help)
    }

    #[test]
    fn every_command_parses() {
        assert_eq!(command_of("migrate"), Command::Migrate(Migrate::Run));
        assert_eq!(
            command_of("migrate status"),
            Command::Migrate(Migrate::Status)
        );
        assert_eq!(
            command_of("migrate new create_users"),
            Command::Migrate(Migrate::New {
                name: "create_users".to_owned()
            })
        );
        assert_eq!(
            command_of("migrate revert"),
            Command::Migrate(Migrate::Revert { count: 1 })
        );
        assert_eq!(
            command_of("migrate revert 3 --yes"),
            Command::Migrate(Migrate::Revert { count: 3 })
        );
        assert_eq!(
            command_of("migrate generate add_email"),
            Command::Migrate(Migrate::Generate {
                name: "add_email".to_owned()
            })
        );
        assert_eq!(command_of("schema pull"), Command::SchemaPull);
        assert_eq!(command_of("schema diff"), Command::SchemaDiff);
        assert_eq!(command_of("console"), Command::Console);
        assert_eq!(command_of(""), Command::Help);
        assert_eq!(command_of("migrate --help"), Command::Help);
        assert_eq!(command_of("-V"), Command::Version);
    }

    #[test]
    fn options_go_anywhere_in_both_spellings() {
        let invocation = parsed(
            "--database-url postgres://u@h/db schema pull --schema app --schema=audit \
             --output=src/schema",
        )
        .unwrap();
        assert_eq!(invocation.command, Command::SchemaPull);
        let options = invocation.options;
        assert_eq!(options.database_url.as_deref(), Some("postgres://u@h/db"));
        assert_eq!(options.schemas, ["app", "audit"]);
        assert_eq!(options.output, Some(PathBuf::from("src/schema")));
        let options = parsed("console --format=json").unwrap().options;
        assert_eq!(options.format, Format::Json);

        let options = parsed("migrate generate x --declared schema.json --migrations db/m")
            .unwrap()
            .options;
        assert_eq!(options.declared, Some(PathBuf::from("schema.json")));
        assert_eq!(options.migrations, Some(PathBuf::from("db/m")));
    }

    #[test]
    fn mistakes_are_usage_errors() {
        for (arguments, message) in [
            ("migrate up", "unknown command `migrate up`"),
            (
                "migrate revert 0",
                "migrate revert takes a positive number of migrations",
            ),
            (
                "migrate revert two",
                "migrate revert takes a positive number of migrations",
            ),
            (
                "migrate new",
                "give the migration a name, such as create_users",
            ),
            (
                "migrate new bad-name",
                "a migration name holds only letters, digits and underscores",
            ),
            ("console --verbose", "unknown option --verbose"),
            ("console --format xml", "--format must be table or json"),
            ("console --database-url", "--database-url needs a value"),
            ("migrate --yes", "--yes only applies to migrate revert"),
            (
                "console --declared s.json",
                "--declared only applies to schema diff and migrate generate",
            ),
            (
                "schema diff --output x",
                "--output only applies to schema pull",
            ),
            (
                "schema pull --output x --format json",
                "schema pull prints JSON to standard output; leave out --output",
            ),
        ] {
            assert_eq!(parsed(arguments), Err(error(message)), "{arguments}");
        }
    }

    #[test]
    fn errors_never_repeat_option_values() {
        let error = parsed("--database-url=postgres://u:secret@h/db --frobnicate").unwrap_err();
        assert!(!error.to_string().contains("secret"));
    }
}
