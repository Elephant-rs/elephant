//! `elephant`: migrations, schema tools and the Elephant Console.

mod args;
mod codegen;
mod commands;
mod config;
mod console;
mod error;
mod output;

use std::fs;
use std::io::ErrorKind;
use std::process::ExitCode;

use args::{Command, USAGE};
use config::{CONFIG_FILE, Config};
use error::CliError;

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            let style = output::Style::detect(&std::io::stderr());
            eprintln!("{} {error}", style.red("error:"));
            ExitCode::from(error.exit_code())
        }
    }
}

fn run() -> Result<(), CliError> {
    let arguments = std::env::args_os()
        .skip(1)
        .map(|argument| {
            argument
                .into_string()
                .map_err(|_| args::ArgsError::invalid_unicode())
        })
        .collect::<Result<Vec<String>, _>>()?;
    let invocation = args::parse(&arguments)?;
    match invocation.command {
        Command::Help => {
            print!("{USAGE}");
            return Ok(());
        }
        Command::Version => {
            println!("elephant {}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        _ => {}
    }

    let file = match fs::read_to_string(CONFIG_FILE) {
        Ok(text) => Some(text),
        Err(error) if error.kind() == ErrorKind::NotFound => None,
        Err(error) => return Err(commands::io_error(CONFIG_FILE.as_ref(), error)),
    };
    let config = Config::resolve(
        &invocation.options,
        |name| std::env::var(name).ok(),
        file.as_deref(),
    )?;

    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| commands::io_error("<runtime>".as_ref(), error))?;
    let options = &invocation.options;
    runtime.block_on(async {
        match &invocation.command {
            Command::Migrate(command) => commands::migrate(command, &config, options).await,
            Command::SchemaPull => commands::schema_pull(&config, options).await,
            Command::SchemaDiff => commands::schema_diff(&config, options).await,
            Command::Console => console::run(&config, options).await,
            Command::Help | Command::Version => Ok(()),
        }
    })
}
