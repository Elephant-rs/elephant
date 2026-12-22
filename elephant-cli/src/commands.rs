//! `migrate` and `schema` commands, on top of Elephant's migration and
//! introspection modules.

use std::fs;
use std::io::{self, BufRead, Write};
use std::path::Path;

use elephant::introspection::{DatabaseSchema, diff, introspect, statement};
use elephant::migration::{MigrationDraft, Migrations, Migrator, draft, version_now, write_draft};
use elephant::{ConnectOptions, Connection};

use crate::args::{Format, Migrate, Options};
use crate::codegen;
use crate::config::Config;
use crate::error::CliError;
use crate::output::{self, Style};

/// Opens the connection. Its target is shown without the password.
pub async fn connect(config: &Config) -> Result<(Connection, ConnectOptions), CliError> {
    let url = config.require_database_url()?;
    let options: ConnectOptions = url.parse().map_err(elephant::Error::from)?;
    let connection = Connection::connect_with(&options).await?;
    Ok((connection, options))
}

fn migrator(config: &Config) -> Result<Migrator, CliError> {
    let migrator = Migrator::new(Migrations::from_directory(&config.migrations)?);
    Ok(match &config.migrations_table {
        Some(table) => migrator.table(table.clone()),
        None => migrator,
    })
}

pub async fn migrate(
    command: &Migrate,
    config: &Config,
    options: &Options,
) -> Result<(), CliError> {
    let style = Style::detect(&io::stdout());
    match command {
        Migrate::New { name } => {
            let empty = MigrationDraft {
                up: "-- Write the migration here.\n".to_owned(),
                down: "-- Write its reversal here, or delete this file to make the migration \
                       irreversible.\n"
                    .to_owned(),
                changes: Vec::new(),
            };
            let path = write_draft(&config.migrations, version_now(), name, &empty)?;
            println!("Created {}", path.display());
            Ok(())
        }
        Migrate::Run => {
            config.require_database_url()?;
            let migrator = migrator(config)?;
            let (mut connection, _) = connect(config).await?;
            let report = migrator.run(&mut connection).await?;
            for missing in &report.missing {
                eprintln!(
                    "{} {}_{} is applied but its files are missing",
                    style.yellow("warning:"),
                    missing.version,
                    missing.name
                );
            }
            if options.format == Format::Json {
                let applied: Vec<String> = report
                    .applied
                    .iter()
                    .map(|ran| {
                        format!(
                            "{{\"version\": {}, \"name\": {}, \"duration_ms\": {}}}",
                            ran.version,
                            output::json_string(&ran.name),
                            ran.duration.as_millis()
                        )
                    })
                    .collect();
                println!("{{\"applied\": [{}]}}", applied.join(", "));
            } else if report.applied.is_empty() {
                println!("No pending migrations.");
            } else {
                for ran in &report.applied {
                    println!(
                        "Applied {}_{} ({} ms)",
                        ran.version,
                        ran.name,
                        ran.duration.as_millis()
                    );
                }
            }
            connection.close().await?;
            Ok(())
        }
        Migrate::Status => {
            config.require_database_url()?;
            let migrator = migrator(config)?;
            let (mut connection, _) = connect(config).await?;
            let status = migrator.status(&mut connection).await?;
            let mut rows: Vec<(i64, Vec<Option<String>>)> = Vec::new();
            let mut add = |version: i64, name: &str, state: &str, applied_at: Option<&str>| {
                rows.push((
                    version,
                    vec![
                        Some(version.to_string()),
                        Some(name.to_owned()),
                        Some(state.to_owned()),
                        applied_at.map(str::to_owned),
                    ],
                ));
            };
            for applied in &status.applied {
                add(
                    applied.version,
                    &applied.name,
                    "applied",
                    Some(&applied.applied_at),
                );
            }
            for changed in &status.changed {
                add(
                    changed.version,
                    &changed.name,
                    "changed",
                    Some(&changed.applied_at),
                );
            }
            for missing in &status.missing {
                add(
                    missing.version,
                    &missing.name,
                    "missing",
                    Some(&missing.applied_at),
                );
            }
            for pending in &status.pending {
                add(pending.version(), pending.name(), "pending", None);
            }
            rows.sort_by_key(|(version, _)| *version);
            let rows: Vec<Vec<Option<String>>> = rows.into_iter().map(|(_, row)| row).collect();
            let columns: Vec<String> = ["version", "name", "state", "applied_at"]
                .map(str::to_owned)
                .to_vec();
            print_rows(&columns, &rows, options.format, style);
            connection.close().await?;
            Ok(())
        }
        Migrate::Revert { count } => {
            config.require_database_url()?;
            let migrator = migrator(config)?;
            let (mut connection, _) = connect(config).await?;
            let status = migrator.status(&mut connection).await?;
            let mut recorded: Vec<(i64, &str)> = status
                .applied
                .iter()
                .chain(&status.changed)
                .chain(&status.missing)
                .map(|applied| (applied.version, applied.name.as_str()))
                .collect();
            recorded.sort();
            let targets: Vec<String> = recorded
                .iter()
                .rev()
                .take(*count)
                .map(|(version, name)| format!("{version}_{name}"))
                .collect();
            if targets.is_empty() {
                println!("No applied migrations.");
                return Ok(());
            }
            if !options.yes {
                let question = format!("Revert {}?", targets.join(", "));
                if !confirm(&question)? {
                    return Err(CliError::Aborted("revert"));
                }
            }
            for ran in migrator.revert(&mut connection, *count).await? {
                println!(
                    "Reverted {}_{} ({} ms)",
                    ran.version,
                    ran.name,
                    ran.duration.as_millis()
                );
            }
            connection.close().await?;
            Ok(())
        }
        Migrate::Generate { name } => {
            let declared = read_declared(config)?;
            let (mut connection, _) = connect(config).await?;
            let current = introspect_for(&mut connection, config, &declared).await?;
            connection.close().await?;
            match draft(&current, &declared)? {
                None => println!("The database matches the declared schema: nothing to generate."),
                Some(draft) => {
                    let path = write_draft(&config.migrations, version_now(), name, &draft)?;
                    println!("Created {} for review.", path.display());
                    if draft.is_destructive() {
                        eprintln!(
                            "{} it has destructive changes, marked in up.sql.",
                            style.red("warning:")
                        );
                    }
                }
            }
            Ok(())
        }
    }
}

pub async fn schema_pull(config: &Config, options: &Options) -> Result<(), CliError> {
    let (mut connection, _) = connect(config).await?;
    let schemas: Vec<&str> = config.schemas.iter().map(String::as_str).collect();
    let schema = introspect(&mut connection, &schemas).await?;
    connection.close().await?;
    if options.format == Format::Json {
        print!("{}", schema.to_json());
        return Ok(());
    }
    let files = codegen::generate(&schema);
    if files.is_empty() {
        eprintln!("No tables or enums in {}.", config.schemas.join(", "));
        return Ok(());
    }
    match &options.output {
        Some(directory) => {
            fs::create_dir_all(directory).map_err(|error| io_error(directory, error))?;
            for file in files {
                let path = directory.join(format!("{}.rs", file.schema));
                fs::write(&path, &file.source).map_err(|error| io_error(&path, error))?;
                println!("Wrote {}", path.display());
            }
        }
        None => {
            for (index, file) in files.iter().enumerate() {
                if index > 0 {
                    println!();
                }
                print!("{}", file.source);
            }
        }
    }
    Ok(())
}

pub async fn schema_diff(config: &Config, options: &Options) -> Result<(), CliError> {
    let style = Style::detect(&io::stdout());
    let declared = read_declared(config)?;
    let (mut connection, _) = connect(config).await?;
    let current = introspect_for(&mut connection, config, &declared).await?;
    connection.close().await?;
    let changes = diff(&current, &declared);
    if options.format == Format::Json {
        let items: Vec<String> = changes
            .iter()
            .map(|change| {
                let (sql, error) = match statement(change) {
                    Ok(sql) => (output::json_string(&sql), "null".to_owned()),
                    Err(error) => ("null".to_owned(), output::json_string(&error.to_string())),
                };
                format!(
                    "{{\"sql\": {sql}, \"destructive\": {}, \"error\": {error}}}",
                    change.is_destructive()
                )
            })
            .collect();
        println!("[{}]", items.join(",\n "));
        return Ok(());
    }
    if changes.is_empty() {
        println!("The database matches the declared schema.");
        return Ok(());
    }
    for change in &changes {
        if change.is_destructive() {
            println!(
                "{}",
                style.red("-- DESTRUCTIVE: can lose data or fail on existing rows")
            );
        }
        match statement(change) {
            Ok(sql) => println!("{sql};"),
            Err(error) => println!("-- {error}"),
        }
    }
    Ok(())
}

/// The declared schema exported by the application, as JSON.
fn read_declared(config: &Config) -> Result<DatabaseSchema, CliError> {
    let path = config.require_declared()?;
    let text = fs::read_to_string(path).map_err(|error| io_error(path, error))?;
    DatabaseSchema::from_json(&text).map_err(|error| CliError::SchemaJson {
        path: path.clone(),
        error,
    })
}

/// Reads the configured schemas and every schema the declaration uses.
async fn introspect_for(
    connection: &mut Connection,
    config: &Config,
    declared: &DatabaseSchema,
) -> Result<DatabaseSchema, CliError> {
    let mut schemas: Vec<&str> = config.schemas.iter().map(String::as_str).collect();
    for table in &declared.tables {
        if !schemas.contains(&table.name.schema.as_str()) {
            schemas.push(&table.name.schema);
        }
    }
    Ok(introspect(connection, &schemas).await?)
}

pub fn print_rows(columns: &[String], rows: &[Vec<Option<String>>], format: Format, style: Style) {
    match format {
        Format::Table => print!("{}", output::table(columns, rows, style)),
        Format::Json => print!("{}", output::json(columns, rows)),
    }
}

/// Asks on stderr and reads the answer from stdin. Only `y` and `yes`
/// confirm; end of input declines.
pub fn confirm(question: &str) -> Result<bool, CliError> {
    eprint!("{question} [y/N] ");
    let _ = io::stderr().flush();
    let mut answer = String::new();
    io::stdin()
        .lock()
        .read_line(&mut answer)
        .map_err(|error| io_error(Path::new("<stdin>"), error))?;
    Ok(matches!(
        answer.trim().to_ascii_lowercase().as_str(),
        "y" | "yes"
    ))
}

pub fn io_error(path: &Path, error: io::Error) -> CliError {
    CliError::Io {
        path: path.to_path_buf(),
        error,
    }
}
