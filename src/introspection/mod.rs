//! Schema tooling: a model of a database's schema, read from `pg_catalog`
//! or declared with `#[derive(Table)]`, the diff between two models and the
//! DDL that applies it.
//!
//! Nothing here is needed to run queries, and nothing applies a diff by
//! itself: the DDL is for a migration that a person reviews.

mod catalog;
mod ddl;
mod declared;
mod diff;
mod json;
mod model;

pub use catalog::{IntrospectionError, MINIMUM_SERVER_VERSION, introspect};
pub use ddl::{DdlError, statement, statements};
pub use declared::DEFAULT_SCHEMA;
pub use diff::{Change, diff};
pub use json::SchemaJsonError;
pub use model::{
    CheckConstraint, ColumnDefault, ColumnDefinition, Coverage, DatabaseSchema, EnumDefinition,
    ExtensionDefinition, ForeignKeyDefinition, GeneratedColumn, Identity, IndexDefinition,
    IndexKey, PrimaryKey, QualifiedName, ReferentialAction, SequenceDefinition, TableDefinition,
    UniqueConstraint,
};
