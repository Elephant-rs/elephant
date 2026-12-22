use super::{ColumnSchema, Table};

/// A Rust type that describes a table: implemented by `#[derive(Table)]`.
///
/// It exposes the table and the schema of its columns, in field order.
pub trait TableSchema {
    fn table() -> Table;

    fn columns() -> Vec<ColumnSchema>;
}
