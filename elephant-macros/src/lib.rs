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
mod newtype;
mod parse;
mod runtime;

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

/// Stores a single-field tuple struct, such as `struct UserId(i64)`, as
/// the PostgreSQL type of its field.
///
/// See the `elephant` crate documentation.
#[proc_macro_derive(PgNewtype, attributes(pg_newtype))]
pub fn derive_pg_newtype(input: TokenStream) -> TokenStream {
    match newtype::parse(input) {
        Ok(newtype) => newtype::generate(&newtype),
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

/// Runs an `async fn main` on a multi-threaded Tokio runtime, so a program
/// needs no direct Tokio dependency to start one.
///
/// ```ignore
/// #[elephant::main]
/// async fn main() -> Result<(), elephant::Error> {
///     // ...
///     Ok(())
/// }
/// ```
///
/// Re-exported as `elephant::main` with the `runtime` feature.
#[proc_macro_attribute]
pub fn main(attribute: TokenStream, item: TokenStream) -> TokenStream {
    match runtime::expand(runtime::Entry::Main, attribute, item) {
        Ok(function) => function,
        Err(error) => error.into_compile_error(),
    }
}

/// Runs an `async fn` test on a single-threaded Tokio runtime, a new one
/// per test.
///
/// ```ignore
/// #[elephant::test]
/// async fn finds_users() {
///     // ...
/// }
/// ```
///
/// Re-exported as `elephant::test` with the `runtime` feature.
#[proc_macro_attribute]
pub fn test(attribute: TokenStream, item: TokenStream) -> TokenStream {
    match runtime::expand(runtime::Entry::Test, attribute, item) {
        Ok(function) => function,
        Err(error) => error.into_compile_error(),
    }
}
