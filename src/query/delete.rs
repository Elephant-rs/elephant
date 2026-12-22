use std::fmt;
use std::marker::PhantomData;

use crate::ast::{DeleteAst, Projection, RowFilter};
use crate::postgres::{CompileError, CompiledQuery, PostgresCompiler};
use crate::schema::Table;

use super::projection::projection_of;
use super::{AllColumns, Expression, IntoProjection, NoReturning};

/// A DELETE that does not yet say which rows it removes.
///
/// It cannot be compiled or executed: choose [`where_`](Self::where_), or
/// [`all_rows`](Self::all_rows) to really delete every row.
///
/// ```compile_fail
/// use elephant::{Elephant, Table};
/// let sessions = Table::new("sessions");
/// let _invalid = Elephant::new().delete_from(sessions).to_sql();
/// ```
#[derive(Clone, Debug)]
pub struct UnfilteredDelete {
    table: Table,
    using: Vec<Table>,
}

impl UnfilteredDelete {
    pub(crate) fn new(table: Table) -> Self {
        Self {
            table,
            using: Vec::new(),
        }
    }

    /// PostgreSQL `DELETE ... USING`, adding a table to join in `WHERE`.
    pub fn using(mut self, table: Table) -> Self {
        self.using.push(table);
        self
    }

    pub fn where_(self, predicate: Expression<bool>) -> DeleteQuery<NoReturning> {
        self.filter(RowFilter::Where(predicate.node))
    }

    /// Deletes every row of the table, deliberately.
    pub fn all_rows(self) -> DeleteQuery<NoReturning> {
        self.filter(RowFilter::AllRows)
    }

    fn filter(self, filter: RowFilter) -> DeleteQuery<NoReturning> {
        DeleteQuery::new(DeleteAst {
            table: self.table,
            using: self.using,
            filter,
            returning: None,
        })
    }
}

/// A DELETE statement. `R` is the row type of its `RETURNING` clause, or
/// [`NoReturning`].
pub struct DeleteQuery<R> {
    pub(crate) ast: DeleteAst,
    marker: PhantomData<fn() -> R>,
}

impl<R> DeleteQuery<R> {
    fn new(ast: DeleteAst) -> Self {
        Self {
            ast,
            marker: PhantomData,
        }
    }

    /// `RETURNING ...`, with the same typed projections as `SELECT`.
    pub fn returning<P: IntoProjection>(self, projection: P) -> DeleteQuery<P::Output> {
        self.with_returning(projection_of(projection))
    }

    /// `RETURNING *`.
    pub fn returning_all(self) -> DeleteQuery<AllColumns> {
        self.with_returning(Projection::All)
    }

    fn with_returning<O>(mut self, projection: Projection) -> DeleteQuery<O> {
        self.ast.returning = Some(projection);
        DeleteQuery::new(self.ast)
    }

    /// Compiles the statement without a database connection.
    pub fn to_sql(&self) -> Result<CompiledQuery, CompileError> {
        PostgresCompiler::new().compile_delete(&self.ast)
    }
}

impl<R> Clone for DeleteQuery<R> {
    fn clone(&self) -> Self {
        Self::new(self.ast.clone())
    }
}

impl<R> fmt::Debug for DeleteQuery<R> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_tuple("DeleteQuery")
            .field(&self.ast)
            .finish()
    }
}
