//! The Elephant Console: SQL and `.` commands read line by line.
//!
//! It reads plain lines from standard input, without line editing. SQL
//! runs through Elephant's connection with text results, at most
//! [`MAX_ROWS`] rows each. Ctrl-C cancels the running statement on the
//! server, or clears the statement being typed.

mod command;
mod inspect;

use std::future::{Future, poll_fn};
use std::io::{self, IsTerminal, Write};
use std::num::NonZeroU32;
use std::pin::pin;
use std::task::Poll;
use std::time::Instant;

use elephant::introspection::{DatabaseSchema, introspect};
use elephant::migration::split_statements;
use elephant::{Connection, DatabaseError};
use tokio::sync::mpsc;

use self::command::{DotCommand, HELP, only_reads};
use crate::args::{Format, Options};
use crate::commands::connect;
use crate::config::Config;
use crate::error::CliError;
use crate::output::{self, Style};

/// Rows fetched per statement. The rest is never sent by the server, so a
/// large result cannot exhaust memory.
pub const MAX_ROWS: u32 = 1000;

struct Console {
    connection: Connection,
    schemas: Vec<String>,
    format: Format,
    style: Style,
    error_style: Style,
    timing: bool,
    interactive: bool,
    failures: usize,
    lines: mpsc::Receiver<String>,
}

/// How rows are shown: as a table, or the first column as plain lines,
/// as an `EXPLAIN` plan reads best.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Display {
    Table,
    Lines,
}

enum Outcome {
    Continue,
    Quit,
}

pub async fn run(config: &Config, options: &Options) -> Result<(), CliError> {
    let (connection, target) = connect(config).await?;
    let interactive = io::stdin().is_terminal();
    let version = connection
        .server_parameter("server_version")
        .and_then(|version| version.split_whitespace().next())
        .unwrap_or("unknown")
        .to_owned();
    let style = Style::detect(&io::stdout());
    println!(
        "{}",
        style.bold(concat!("Elephant ", env!("CARGO_PKG_VERSION")))
    );
    println!("Database: {target}");
    println!("PostgreSQL {version}");
    if interactive {
        println!("Type .help for commands. SQL ends with ;");
    }
    println!();

    let mut console = Console {
        connection,
        schemas: config.schemas.clone(),
        format: options.format,
        style,
        error_style: Style::detect(&io::stderr()),
        timing: false,
        interactive,
        failures: 0,
        lines: read_lines(),
    };
    console.repl().await;
    let failures = console.failures;
    // The session is over; a failure to say goodbye changes nothing.
    let _ = console.connection.close().await;
    if !interactive && failures > 0 {
        return Err(CliError::StatementsFailed(failures));
    }
    Ok(())
}

/// Standard input, one line per message, read on its own thread so that
/// Ctrl-C can be handled while waiting for input.
fn read_lines() -> mpsc::Receiver<String> {
    let (sender, receiver) = mpsc::channel(1);
    std::thread::spawn(move || {
        let stdin = io::stdin();
        loop {
            let mut line = String::new();
            match stdin.read_line(&mut line) {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    if sender.blocking_send(line).is_err() {
                        break;
                    }
                }
            }
        }
    });
    receiver
}

/// Ctrl-C while `future` runs.
enum Raced<T> {
    Done(T),
    Interrupted,
}

async fn or_interrupt<F: Future>(future: F) -> Raced<F::Output> {
    let mut future = pin!(future);
    let mut interrupt = pin!(tokio::signal::ctrl_c());
    poll_fn(|context| {
        if let Poll::Ready(output) = future.as_mut().poll(context) {
            return Poll::Ready(Raced::Done(output));
        }
        match interrupt.as_mut().poll(context) {
            Poll::Ready(Ok(())) => Poll::Ready(Raced::Interrupted),
            // Without a signal handler, Ctrl-C simply ends the process.
            Poll::Ready(Err(_)) | Poll::Pending => Poll::Pending,
        }
    })
    .await
}

impl Console {
    async fn repl(&mut self) {
        let mut buffer = String::new();
        loop {
            if self.interactive {
                print!(
                    "{}",
                    if buffer.is_empty() {
                        "elephant> "
                    } else {
                        "       -> "
                    }
                );
                let _ = io::stdout().flush();
            }
            let line = match or_interrupt(self.lines.recv()).await {
                Raced::Interrupted => {
                    buffer.clear();
                    println!();
                    continue;
                }
                Raced::Done(None) => break,
                Raced::Done(Some(line)) => line,
            };
            if buffer.trim().is_empty() && line.trim_start().starts_with('.') {
                buffer.clear();
                match command::parse(&line) {
                    Ok(command) => {
                        if let Outcome::Quit = self.dot_command(command).await {
                            return;
                        }
                    }
                    Err(message) => self.fail(&message),
                }
                continue;
            }
            buffer.push_str(&line);
            let split = split_statements(&buffer);
            let statements: Vec<String> =
                split.statements.iter().map(|s| (*s).to_owned()).collect();
            let remainder = split.remainder.map(str::to_owned);
            for statement in statements {
                self.sql(&statement).await;
            }
            buffer = remainder.unwrap_or_default();
            if buffer.is_empty() {
                continue;
            }
            buffer.push('\n');
            // Remove the newline added above when the line already had one.
            if buffer.ends_with("\n\n") {
                buffer.pop();
            }
        }
        if !buffer.trim().is_empty() {
            self.sql(buffer.trim()).await;
        }
    }

    async fn dot_command(&mut self, command: DotCommand) -> Outcome {
        match command {
            DotCommand::Quit => return Outcome::Quit,
            DotCommand::Help => print!("{HELP}"),
            DotCommand::Timing(on) => {
                self.timing = on;
                println!("Timing is {}.", if on { "on" } else { "off" });
            }
            DotCommand::Explain(sql) => self.run(&format!("EXPLAIN {sql}"), Display::Lines).await,
            DotCommand::ExplainAnalyze(sql) => {
                if !only_reads(&sql)
                    && !self
                        .confirm("EXPLAIN ANALYZE runs the statement. Run it?")
                        .await
                {
                    println!("Not run.");
                    return Outcome::Continue;
                }
                self.run(&format!("EXPLAIN ANALYZE {sql}"), Display::Lines)
                    .await;
            }
            DotCommand::Tables => {
                if let Some(schema) = self.schema().await {
                    print!("{}", inspect::tables(&schema, self.style));
                }
            }
            DotCommand::Describe(name) => {
                if let Some(schema) = self.schema().await {
                    match inspect::find(&schema, &self.schemas, &name) {
                        Some(table) => print!("{}", inspect::describe(table, self.style)),
                        None => {
                            self.fail(&format!("no table {name} in {}", self.schemas.join(", ")))
                        }
                    }
                }
            }
            DotCommand::Indexes(name) => {
                if let Some(schema) = self.schema().await {
                    match inspect::find(&schema, &self.schemas, &name) {
                        Some(table) => print!("{}", inspect::indexes(table, self.style)),
                        None => {
                            self.fail(&format!("no table {name} in {}", self.schemas.join(", ")))
                        }
                    }
                }
            }
            DotCommand::Schema(name) => {
                if let Some(schema) = self.schema().await {
                    let table = match &name {
                        None => None,
                        Some(name) => match inspect::find(&schema, &self.schemas, name) {
                            Some(table) => Some(table),
                            None => {
                                self.fail(&format!(
                                    "no table {name} in {}",
                                    self.schemas.join(", ")
                                ));
                                return Outcome::Continue;
                            }
                        },
                    };
                    match inspect::ddl(&schema, table) {
                        Ok(ddl) => print!("{ddl}"),
                        Err(message) => self.fail(&message),
                    }
                }
            }
        }
        Outcome::Continue
    }

    async fn schema(&mut self) -> Option<DatabaseSchema> {
        let schemas: Vec<&str> = self.schemas.iter().map(String::as_str).collect();
        match introspect(&mut self.connection, &schemas).await {
            Ok(schema) => Some(schema),
            Err(error) => {
                self.fail(&error.to_string());
                None
            }
        }
    }

    async fn sql(&mut self, sql: &str) {
        self.run(sql, Display::Table).await;
    }

    /// Runs one statement. Ctrl-C asks the server to cancel it, and the
    /// statement then ends with PostgreSQL's cancellation error.
    async fn run(&mut self, sql: &str, display: Display) {
        let started = Instant::now();
        let mut token = self.connection.cancel_token();
        let limit = NonZeroU32::new(MAX_ROWS).unwrap_or(NonZeroU32::MIN);
        let result = {
            let mut query = pin!(self.connection.query_text(sql, limit));
            let mut interrupt = pin!(tokio::signal::ctrl_c());
            poll_fn(|context| {
                if let Poll::Ready(result) = query.as_mut().poll(context) {
                    return Poll::Ready(result);
                }
                if token.is_some()
                    && let Poll::Ready(Ok(())) = interrupt.as_mut().poll(context)
                    && let Some(token) = token.take()
                {
                    tokio::spawn(async move {
                        // If cancelling fails, the statement simply finishes.
                        let _ = token.cancel().await;
                    });
                }
                Poll::Pending
            })
            .await
        };
        let elapsed = started.elapsed();

        match result {
            Ok(result) => {
                if result.columns().is_empty() {
                    println!("{}", result.command_tag());
                } else if display == Display::Lines {
                    for row in result.rows() {
                        println!("{}", row.first().cloned().flatten().unwrap_or_default());
                    }
                } else {
                    match self.format {
                        Format::Table => print!(
                            "{}",
                            output::table(result.columns(), result.rows(), self.style)
                        ),
                        Format::Json => print!("{}", output::json(result.columns(), result.rows())),
                    }
                    if result.is_truncated() {
                        eprintln!(
                            "{} only the first {MAX_ROWS} rows were fetched; add LIMIT or a WHERE clause to see others.",
                            self.error_style.yellow("note:")
                        );
                    }
                }
            }
            Err(error) => match error.as_database_error() {
                Some(database) => {
                    self.failures += 1;
                    eprint!("{}", database_error(database, sql, self.error_style));
                }
                None => self.fail(&error.to_string()),
            },
        }
        if self.timing {
            println!("Time: {:.3} ms", elapsed.as_secs_f64() * 1000.0);
        }
    }

    async fn confirm(&mut self, question: &str) -> bool {
        eprint!("{question} [y/N] ");
        let _ = io::stderr().flush();
        match self.lines.recv().await {
            Some(answer) => matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes"),
            None => false,
        }
    }

    fn fail(&mut self, message: &str) {
        self.failures += 1;
        eprintln!("{} {message}", self.error_style.red("error:"));
    }
}

/// PostgreSQL's error with every useful field, and the position it points
/// at, as psql shows it.
pub fn database_error(error: &DatabaseError, sql: &str, style: Style) -> String {
    let mut out = format!(
        "{} {} (SQLSTATE {})\n",
        style.red(&format!("{}:", error.severity())),
        error.message(),
        error.code()
    );
    if let Some(position) = error.position() {
        let position = usize::try_from(position).unwrap_or(0).saturating_sub(1);
        let mut line_start = 0;
        let mut line_number = 1;
        let mut column = 0;
        for (index, character) in sql.chars().enumerate() {
            if index == position {
                break;
            }
            if character == '\n' {
                line_number += 1;
                line_start = index + 1;
                column = 0;
            } else {
                column += 1;
            }
        }
        let line: String = sql
            .chars()
            .skip(line_start)
            .take_while(|character| *character != '\n')
            .collect();
        let prefix = format!("LINE {line_number}: ");
        let pointer_column =
            output::width(&prefix) + output::width(&line.chars().take(column).collect::<String>());
        out.push_str(&format!(
            "{prefix}{line}\n{}^\n",
            " ".repeat(pointer_column)
        ));
    }
    if let Some(detail) = error.detail() {
        out.push_str(&format!("DETAIL: {detail}\n"));
    }
    if let Some(hint) = error.hint() {
        out.push_str(&format!("HINT: {hint}\n"));
    }
    for (label, value) in [
        ("SCHEMA", error.schema()),
        ("TABLE", error.table()),
        ("COLUMN", error.column()),
        ("CONSTRAINT", error.constraint()),
    ] {
        if let Some(value) = value {
            out.push_str(&format!("{label}: {value}\n"));
        }
    }
    out
}
