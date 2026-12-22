use std::fmt;
use std::marker::PhantomData;

use crate::ast::{ConflictAction, ConflictTarget, InsertAst, InsertSource, OnConflict, Projection};
use crate::postgres::{CompileError, CompiledQuery, PostgresCompiler};
use crate::schema::{Identifier, Table};

use super::assignment::assignments_of;
use super::column_list::column_names;
use super::projection::projection_of;
use super::{
    AllColumns, Expression, Insertable, IntoAssignments, IntoColumnList, IntoProjection,
    NoReturning, SelectQuery,
};

/// `INSERT INTO` a table, before its rows are chosen.
#[derive(Clone, Debug)]
pub struct InsertInto {
    table: Table,
}

impl InsertInto {
    pub(crate) fn new(table: Table) -> Self {
        Self { table }
    }

    /// `VALUES (...)` with one row. The column list follows the order of
    /// the assignments.
    pub fn values<A: IntoAssignments>(self, row: A) -> InsertQuery<NoReturning> {
        self.source(InsertSource::Values(vec![assignments_of(row)]))
    }

    /// `VALUES (...), (...)` with several rows. Every row must assign the
    /// same columns in the same order, and there must be at least one row;
    /// otherwise `to_sql` fails with a [`CompileError`].
    pub fn values_many<A, I>(self, rows: I) -> InsertQuery<NoReturning>
    where
        A: IntoAssignments,
        I: IntoIterator<Item = A>,
    {
        self.source(InsertSource::Values(
            rows.into_iter().map(assignments_of).collect(),
        ))
    }

    /// `VALUES (...)` from a value whose type derives `Table`.
    pub fn value<V: Insertable>(self, row: &V) -> InsertQuery<NoReturning> {
        self.values(row.assignments())
    }

    /// `VALUES (...), (...)` from several values whose type derives `Table`.
    pub fn values_from<'a, V, I>(self, rows: I) -> InsertQuery<NoReturning>
    where
        V: Insertable + 'a,
        I: IntoIterator<Item = &'a V>,
    {
        self.values_many(rows.into_iter().map(Insertable::assignments))
    }

    /// `DEFAULT VALUES`: one row where every column takes its default.
    pub fn default_values(self) -> InsertQuery<NoReturning> {
        self.source(InsertSource::DefaultValues)
    }

    /// Chooses the columns that an `INSERT ... SELECT` fills.
    pub fn columns<C: IntoColumnList>(self, columns: C) -> InsertColumns<C::Output> {
        InsertColumns {
            table: self.table,
            columns: column_names(columns),
            marker: PhantomData,
        }
    }

    fn source(self, source: InsertSource) -> InsertQuery<NoReturning> {
        InsertQuery::new(InsertAst {
            table: self.table,
            source,
            on_conflict: None,
            returning: None,
        })
    }
}

/// The target columns of an `INSERT ... SELECT`. `O` is their Rust row type.
pub struct InsertColumns<O> {
    table: Table,
    columns: Vec<Identifier>,
    marker: PhantomData<fn() -> O>,
}

impl<O> InsertColumns<O> {
    /// `INSERT INTO "t" (...) SELECT ...`. The query must project the column
    /// types, in order:
    ///
    /// ```compile_fail
    /// use elephant::{Elephant, Table};
    /// let db = Elephant::new();
    /// let users = Table::new("users");
    /// let archive = Table::new("archive");
    /// let name = users.column::<String>("name");
    /// let archived_id = archive.column::<i32>("id");
    /// let _invalid = db
    ///     .insert_into(archive.clone())
    ///     .columns(&archived_id)
    ///     .select(db.select(&name).from(users));
    /// ```
    pub fn select(self, query: SelectQuery<O>) -> InsertQuery<NoReturning> {
        InsertQuery::new(InsertAst {
            table: self.table,
            source: InsertSource::Select {
                columns: self.columns,
                query: Box::new(query.ast),
            },
            on_conflict: None,
            returning: None,
        })
    }
}

impl<O> fmt::Debug for InsertColumns<O> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("InsertColumns")
            .field("table", &self.table)
            .field("columns", &self.columns)
            .finish()
    }
}

/// An INSERT statement. `R` is the row type of its `RETURNING` clause, or
/// [`NoReturning`].
pub struct InsertQuery<R> {
    pub(crate) ast: InsertAst,
    marker: PhantomData<fn() -> R>,
}

impl<R> InsertQuery<R> {
    fn new(ast: InsertAst) -> Self {
        Self {
            ast,
            marker: PhantomData,
        }
    }

    /// `ON CONFLICT DO NOTHING` for a conflict on any unique constraint.
    pub fn on_conflict_do_nothing(mut self) -> Self {
        self.ast.on_conflict = Some(OnConflict {
            target: None,
            action: ConflictAction::Nothing,
        });
        self
    }

    /// `ON CONFLICT ("a", ...)`, naming the columns of a unique index.
    pub fn on_conflict<C: IntoColumnList>(self, columns: C) -> InsertConflict<R> {
        InsertConflict {
            target: ConflictTarget::Columns(column_names(columns)),
            query: self,
        }
    }

    /// `ON CONFLICT ON CONSTRAINT "name"`. The name is an identifier.
    pub fn on_conflict_on_constraint(self, constraint: impl Into<String>) -> InsertConflict<R> {
        InsertConflict {
            target: ConflictTarget::Constraint(Identifier::new(constraint)),
            query: self,
        }
    }

    /// `RETURNING ...`, with the same typed projections as `SELECT`.
    pub fn returning<P: IntoProjection>(self, projection: P) -> InsertQuery<P::Output> {
        self.with_returning(projection_of(projection))
    }

    /// `RETURNING *`.
    pub fn returning_all(self) -> InsertQuery<AllColumns> {
        self.with_returning(Projection::All)
    }

    fn with_returning<O>(mut self, projection: Projection) -> InsertQuery<O> {
        self.ast.returning = Some(projection);
        InsertQuery::new(self.ast)
    }

    /// Compiles the statement without a database connection.
    pub fn to_sql(&self) -> Result<CompiledQuery, CompileError> {
        PostgresCompiler::new().compile_insert(&self.ast)
    }
}

impl<R> Clone for InsertQuery<R> {
    fn clone(&self) -> Self {
        Self::new(self.ast.clone())
    }
}

impl<R> fmt::Debug for InsertQuery<R> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_tuple("InsertQuery")
            .field(&self.ast)
            .finish()
    }
}

/// An INSERT whose `ON CONFLICT` target is chosen and whose action is not.
pub struct InsertConflict<R> {
    query: InsertQuery<R>,
    target: ConflictTarget,
}

impl<R> InsertConflict<R> {
    pub fn do_nothing(self) -> InsertQuery<R> {
        self.action(ConflictAction::Nothing)
    }

    /// `DO UPDATE SET ...`. Use [`excluded`](super::excluded) to refer to
    /// the values the INSERT proposed.
    pub fn do_update<A: IntoAssignments>(self, assignments: A) -> InsertQuery<R> {
        self.action(ConflictAction::Update {
            assignments: assignments_of(assignments),
            selection: None,
        })
    }

    /// `DO UPDATE SET ... WHERE ...`: rows failing the predicate are left
    /// unchanged.
    pub fn do_update_where<A: IntoAssignments>(
        self,
        assignments: A,
        predicate: Expression<bool>,
    ) -> InsertQuery<R> {
        self.action(ConflictAction::Update {
            assignments: assignments_of(assignments),
            selection: Some(predicate.node),
        })
    }

    fn action(mut self, action: ConflictAction) -> InsertQuery<R> {
        self.query.ast.on_conflict = Some(OnConflict {
            target: Some(self.target),
            action,
        });
        self.query
    }
}

impl<R> fmt::Debug for InsertConflict<R> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("InsertConflict")
            .field("query", &self.query)
            .field("target", &self.target)
            .finish()
    }
}
