use std::fmt;
use std::marker::PhantomData;

use crate::ast::{Projection, RowFilter, UpdateAst};
use crate::postgres::{CompileError, CompiledQuery, PostgresCompiler};
use crate::schema::Table;

use super::assignment::assignments_of;
use super::projection::projection_of;
use super::{AllColumns, Expression, IntoAssignments, IntoProjection, NoReturning};

/// `UPDATE` of a table, before its `SET` clause.
#[derive(Clone, Debug)]
pub struct Update {
    table: Table,
}

impl Update {
    pub(crate) fn new(table: Table) -> Self {
        Self { table }
    }

    /// `SET "column" = ...`. Values become parameters.
    pub fn set<A: IntoAssignments>(self, assignments: A) -> UnfilteredUpdate {
        UnfilteredUpdate {
            table: self.table,
            assignments: assignments_of(assignments),
            from: Vec::new(),
        }
    }
}

/// An UPDATE that does not yet say which rows it changes.
///
/// It cannot be compiled or executed: choose [`where_`](Self::where_), or
/// [`all_rows`](Self::all_rows) to really change every row.
///
/// ```compile_fail
/// use elephant::{Elephant, Table};
/// let users = Table::new("users");
/// let active = users.column::<bool>("active");
/// let _invalid = Elephant::new().update(users).set(active.set(false)).to_sql();
/// ```
#[derive(Clone, Debug)]
pub struct UnfilteredUpdate {
    table: Table,
    assignments: Vec<crate::ast::Assignment>,
    from: Vec<Table>,
}

impl UnfilteredUpdate {
    /// PostgreSQL `UPDATE ... FROM`, adding a table to join in `WHERE`.
    pub fn from(mut self, table: Table) -> Self {
        self.from.push(table);
        self
    }

    pub fn where_(self, predicate: Expression<bool>) -> UpdateQuery<NoReturning> {
        self.filter(RowFilter::Where(predicate.node))
    }

    /// Updates every row of the table, deliberately.
    pub fn all_rows(self) -> UpdateQuery<NoReturning> {
        self.filter(RowFilter::AllRows)
    }

    fn filter(self, filter: RowFilter) -> UpdateQuery<NoReturning> {
        UpdateQuery::new(UpdateAst {
            table: self.table,
            assignments: self.assignments,
            from: self.from,
            filter,
            returning: None,
        })
    }
}

/// An UPDATE statement. `R` is the row type of its `RETURNING` clause, or
/// [`NoReturning`].
pub struct UpdateQuery<R> {
    pub(crate) ast: UpdateAst,
    marker: PhantomData<fn() -> R>,
}

impl<R> UpdateQuery<R> {
    fn new(ast: UpdateAst) -> Self {
        Self {
            ast,
            marker: PhantomData,
        }
    }

    /// `RETURNING ...`, with the same typed projections as `SELECT`.
    pub fn returning<P: IntoProjection>(self, projection: P) -> UpdateQuery<P::Output> {
        self.with_returning(projection_of(projection))
    }

    /// `RETURNING *`.
    pub fn returning_all(self) -> UpdateQuery<AllColumns> {
        self.with_returning(Projection::All)
    }

    fn with_returning<O>(mut self, projection: Projection) -> UpdateQuery<O> {
        self.ast.returning = Some(projection);
        UpdateQuery::new(self.ast)
    }

    /// Compiles the statement without a database connection.
    pub fn to_sql(&self) -> Result<CompiledQuery, CompileError> {
        PostgresCompiler::new().compile_update(&self.ast)
    }
}

impl<R> Clone for UpdateQuery<R> {
    fn clone(&self) -> Self {
        Self::new(self.ast.clone())
    }
}

impl<R> fmt::Debug for UpdateQuery<R> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_tuple("UpdateQuery")
            .field(&self.ast)
            .finish()
    }
}
