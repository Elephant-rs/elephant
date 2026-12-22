//! Versioned SQL migrations: reading them from files or the binary,
//! applying and reverting them, and drafting new ones from a schema diff.
//!
//! A migration is a directory named `<version>_<name>` with an `up.sql`
//! and an optional `down.sql`:
//!
//! ```text
//! migrations/
//! ├── 20261220120000_create_users/
//! │   ├── up.sql
//! │   └── down.sql
//! └── 20261221090000_add_users_email_index/
//!     └── up.sql
//! ```
//!
//! The version orders migrations. Without `down.sql` a migration cannot be
//! reverted. A script whose first line is `-- elephant:no-transaction`
//! runs outside a transaction, one statement at a time.
//!
//! # Embedding
//!
//! With the `derive` feature, `embed_migrations!("migrations")` reads the
//! directory at compile time, so a binary can apply its migrations at
//! startup without shipping the files. Changing a script rebuilds the
//! crate; adding a migration directory does not, unless a build script
//! prints `cargo:rerun-if-changed=migrations`.

mod error;
mod generate;
mod migrator;
mod script;
mod source;

#[cfg(feature = "derive")]
pub use elephant_macros::embed_migrations;
pub use error::MigrationError;
pub use generate::{MigrationDraft, draft, version_now, write_draft};
pub use migrator::{AppliedMigration, DEFAULT_TABLE, MigrationStatus, Migrator, Ran, RunReport};
pub use script::{NO_TRANSACTION_MARKER, SplitStatements, split_statements};
pub use source::{Migration, Migrations};
