use crate::ast::{CopyDirection, Projection, SelectAst};

use crate::schema::Table;

use super::projection::projection_of;
use super::{
    AllColumns, CopyQuery, InsertInto, IntoProjection, RawQuery, SelectQuery, UnfilteredDelete,
    Update,
};

/// The entry point for building queries.
///
/// It holds no connection and performs no I/O; it only starts query
/// construction.
#[derive(Debug, Default, Clone, Copy)]
pub struct Elephant;

impl Elephant {
    pub const fn new() -> Self {
        Self
    }

    /// `SELECT` with an explicit projection: one item or a tuple of items.
    pub fn select<P: IntoProjection>(&self, projection: P) -> SelectQuery<P::Output> {
        SelectQuery::new(SelectAst::new(projection_of(projection)))
    }

    /// `SELECT *`.
    pub fn select_all(&self) -> SelectQuery<AllColumns> {
        SelectQuery::new(SelectAst::new(Projection::All))
    }

    /// `INSERT INTO table`.
    pub fn insert_into(&self, table: Table) -> InsertInto {
        InsertInto::new(table)
    }

    /// `UPDATE table`.
    pub fn update(&self, table: Table) -> Update {
        Update::new(table)
    }

    /// `DELETE FROM table`. It must be given `where_` or `all_rows` before it
    /// can run.
    pub fn delete_from(&self, table: Table) -> UnfilteredDelete {
        UnfilteredDelete::new(table)
    }

    /// `COPY table FROM STDIN`, to load rows streamed by the client.
    pub fn copy_from_stdin(&self, table: Table) -> CopyQuery {
        CopyQuery::new(table, CopyDirection::FromStdin)
    }

    /// `COPY table TO STDOUT`, to stream rows to the client.
    pub fn copy_to_stdout(&self, table: Table) -> CopyQuery {
        CopyQuery::new(table, CopyDirection::ToStdout)
    }

    /// Raw SQL with `$1`, `$2`, ... placeholders, for PostgreSQL features the
    /// query builder does not cover. Values are bound with `bind`.
    pub fn raw(&self, sql: impl Into<String>) -> RawQuery {
        RawQuery::new(sql.into())
    }
}
