//! `#[derive(Table)]`, `#[derive(PgEnum)]` and `embed_migrations!` for
//! Elephant. Use them through the `elephant` crate.
//!
//! The macro only turns a struct into schema metadata and the
//! implementations Elephant defines (`Column` constants, `TableSchema`,
//! `FromRow`, `Insertable`). Query semantics stay in Elephant.

mod embed;
mod enumeration;
mod error;
mod generate;
mod literal;
mod parse;

use proc_macro::TokenStream;

/// Derives the table schema of a struct with named fields.
///
/// See the `elephant` crate documentation for the attributes.
#[proc_macro_derive(Table, attributes(table, column))]
pub fn derive_table(input: TokenStream) -> TokenStream {
    match parse::parse(input) {
        Ok(table) => generate::generate(&table),
        Err(error) => error.into_compile_error(),
    }
}

/// Maps a fieldless enum to a PostgreSQL enum type by label.
///
/// See the `elephant` crate documentation for the attributes.
#[proc_macro_derive(PgEnum, attributes(pg_enum))]
pub fn derive_pg_enum(input: TokenStream) -> TokenStream {
    match enumeration::parse(input) {
        Ok(enumeration) => enumeration::generate(&enumeration),
        Err(error) => error.into_compile_error(),
    }
}

/// Embeds a migrations directory, relative to the crate's `Cargo.toml`
/// (`"migrations"` by default), as `elephant::migration::Migrations`.
///
/// See `elephant::migration` for the directory layout.
#[proc_macro]
pub fn embed_migrations(input: TokenStream) -> TokenStream {
    match embed::expand(input) {
        Ok(migrations) => migrations,
        Err(error) => error.into_compile_error(),
    }
}
