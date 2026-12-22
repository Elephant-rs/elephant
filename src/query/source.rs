//! What `FROM` and joins accept: tables, CTEs and derived tables.

use std::fmt;
use std::marker::PhantomData;

use crate::ast::{SelectAst, TableSource};
use crate::decode::Decode;
use crate::schema::{Column, Identifier, Table};

use super::row_columns::projection_names;
use super::{Cte, RowColumns};

/// A derived table, `(SELECT ...) AS alias (columns)`, created with
/// `SelectQuery::alias`. PostgreSQL requires the alias, so a subquery can
/// only be used in `FROM` through this type.
///
/// Its columns are typed and named after the projection, like a [`Cte`]'s.
pub struct Derived<O> {
    query: SelectAst,
    alias: Identifier,
    columns: Vec<Identifier>,
    lateral: bool,
    marker: PhantomData<fn() -> O>,
}

impl<O> Derived<O> {
    pub(crate) fn new(query: SelectAst, alias: Identifier) -> Self {
        Self {
            columns: projection_names(&query.projection),
            query,
            alias,
            lateral: false,
            marker: PhantomData,
        }
    }

    /// `LATERAL`: the subquery may reference columns of the items before it
    /// in `FROM`.
    pub fn lateral(mut self) -> Self {
        self.lateral = true;
        self
    }

    /// The derived table as a table, for qualifying its columns.
    pub fn table(&self) -> Table {
        Table::new(self.alias.as_str())
    }
}

impl<O: RowColumns> Derived<O> {
    /// The typed columns of a derived table with a tuple projection.
    pub fn columns(&self) -> O::Columns {
        O::columns(&self.table(), &self.columns)
    }
}

impl<O: Decode> Derived<O> {
    /// The typed column of a derived table with a single-item projection.
    pub fn column(&self) -> Column<O> {
        let name = self
            .columns
            .first()
            .map_or("column1", Identifier::as_str)
            .to_owned();
        Column::new(self.table(), name)
    }
}

impl<O> Clone for Derived<O> {
    fn clone(&self) -> Self {
        Self {
            query: self.query.clone(),
            alias: self.alias.clone(),
            columns: self.columns.clone(),
            lateral: self.lateral,
            marker: PhantomData,
        }
    }
}

impl<O> fmt::Debug for Derived<O> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Derived")
            .field("query", &self.query)
            .field("alias", &self.alias)
            .field("lateral", &self.lateral)
            .finish()
    }
}

mod sealed {
    pub trait IntoTableSource {
        fn into_table_source(self) -> crate::ast::TableSource;
    }
}

/// An item of `FROM` or a join: a [`Table`], a [`Cte`] or a [`Derived`]
/// table.
pub trait IntoTableSource: sealed::IntoTableSource {}

impl sealed::IntoTableSource for Table {
    fn into_table_source(self) -> TableSource {
        TableSource::Table(self)
    }
}

impl IntoTableSource for Table {}

impl<O> sealed::IntoTableSource for &Cte<O> {
    fn into_table_source(self) -> TableSource {
        TableSource::Table(self.table())
    }
}

impl<O> IntoTableSource for &Cte<O> {}

impl<O> sealed::IntoTableSource for Derived<O> {
    fn into_table_source(self) -> TableSource {
        TableSource::Subquery {
            query: Box::new(self.query),
            alias: self.alias,
            columns: self.columns,
            lateral: self.lateral,
        }
    }
}

impl<O> IntoTableSource for Derived<O> {}

pub(crate) fn table_source<S: IntoTableSource>(source: S) -> TableSource {
    sealed::IntoTableSource::into_table_source(source)
}
