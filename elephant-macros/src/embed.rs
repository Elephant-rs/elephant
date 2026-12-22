//! `embed_migrations!`: reads a migrations directory at compile time.

use std::fs;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use proc_macro::{Span, TokenStream, TokenTree};

use crate::error::Error;
use crate::literal::{quoted, string_value};

struct Embedded {
    version: i64,
    name: String,
    up: PathBuf,
    down: Option<PathBuf>,
}

pub(crate) fn expand(input: TokenStream) -> Result<TokenStream, Error> {
    let tokens: Vec<TokenTree> = input.into_iter().collect();
    let (relative, span) = match tokens.as_slice() {
        [] => ("migrations".to_owned(), Span::call_site()),
        [TokenTree::Literal(literal)] => {
            let value = string_value(&literal.to_string()).ok_or_else(|| {
                Error::new(
                    literal.span(),
                    "expected a string literal: the migrations directory",
                )
            })?;
            (value, literal.span())
        }
        [other, ..] => {
            return Err(Error::new(
                other.span(),
                "expected a string literal: the migrations directory, relative to Cargo.toml",
            ));
        }
    };
    let manifest = std::env::var("CARGO_MANIFEST_DIR")
        .map_err(|_| Error::new(span, "CARGO_MANIFEST_DIR is not set"))?;
    let directory = Path::new(&manifest).join(&relative);
    let migrations = read(&directory).map_err(|message| Error::new(span, message))?;

    let mut code = String::from("::elephant::migration::Migrations::embedded(&[");
    for migration in &migrations {
        let down = match &migration.down {
            Some(path) => format!(
                "::core::option::Option::Some(::core::include_str!({}))",
                path_literal(path)?
            ),
            None => "::core::option::Option::None".to_owned(),
        };
        code.push_str(&format!(
            "({}i64, {}, ::core::include_str!({}), {down}),",
            migration.version,
            quoted(&migration.name),
            path_literal(&migration.up)?
        ));
    }
    code.push_str("])");
    TokenStream::from_str(&code).map_err(|error| Error::new(span, error.to_string()))
}

fn path_literal(path: &Path) -> Result<String, Error> {
    path.to_str().map(quoted).ok_or_else(|| {
        Error::new(
            Span::call_site(),
            format!("{} is not UTF-8", path.display()),
        )
    })
}

/// The same rules as `Migrations::from_directory`, checked at compile time.
fn read(directory: &Path) -> Result<Vec<Embedded>, String> {
    let entries = fs::read_dir(directory)
        .map_err(|error| format!("cannot read {}: {error}", directory.display()))?;
    let mut migrations = Vec::new();
    for entry in entries {
        let entry =
            entry.map_err(|error| format!("cannot read {}: {error}", directory.display()))?;
        let path = entry.path();
        let file_name = entry.file_name();
        let file_name = file_name
            .to_str()
            .ok_or_else(|| format!("{} is not UTF-8", path.display()))?;
        if file_name.starts_with('.') || !path.is_dir() {
            continue;
        }
        let (version, name) = directory_name(file_name).ok_or_else(|| {
            format!(
                "{}: a migration directory must be named <version>_<name>",
                path.display()
            )
        })?;
        let up = path.join("up.sql");
        if !up.is_file() {
            return Err(format!("{}: migration has no up.sql", path.display()));
        }
        let down = path.join("down.sql");
        migrations.push(Embedded {
            version,
            name: name.to_owned(),
            up,
            down: down.is_file().then_some(down),
        });
    }
    migrations.sort_by_key(|migration| migration.version);
    if let Some(pair) = migrations
        .windows(2)
        .find(|pair| pair[0].version == pair[1].version)
    {
        return Err(format!(
            "more than one migration has version {}",
            pair[0].version
        ));
    }
    Ok(migrations)
}

fn directory_name(name: &str) -> Option<(i64, &str)> {
    let (version, name) = name.split_once('_')?;
    let valid_version = !version.is_empty() && version.bytes().all(|byte| byte.is_ascii_digit());
    if !valid_version || name.is_empty() {
        return None;
    }
    Some((version.parse().ok()?, name))
}
