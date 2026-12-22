use crate::schema::{Identifier, Table};

use super::{Expression, Projection, SelectAst};

/// `"column" = value` in `SET`, or one column and value of an `INSERT` row.
#[derive(Clone, Debug, PartialEq)]
pub struct Assignment {
    pub(crate) column: Identifier,
    pub(crate) value: Expression,
}

#[derive(Clone, Debug, PartialEq)]
pub enum InsertSource {
    /// `VALUES (...), (...)`. Each row lists its own assignments; the
    /// compiler rejects rows whose columns differ and empty row lists.
    Values(Vec<Vec<Assignment>>),
    DefaultValues,
    /// `("a", "b") SELECT ...`.
    Select {
        columns: Vec<Identifier>,
        query: Box<SelectAst>,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub enum ConflictTarget {
    Columns(Vec<Identifier>),
    Constraint(Identifier),
}

#[derive(Clone, Debug, PartialEq)]
pub enum ConflictAction {
    Nothing,
    Update {
        assignments: Vec<Assignment>,
        selection: Option<Expression>,
    },
}

/// `ON CONFLICT`. A `DO UPDATE` always has a target: the builder only
/// offers it after one is chosen.
#[derive(Clone, Debug, PartialEq)]
pub struct OnConflict {
    pub(crate) target: Option<ConflictTarget>,
    pub(crate) action: ConflictAction,
}

/// Semantic representation of an INSERT statement. It contains no SQL text.
#[derive(Clone, Debug, PartialEq)]
pub struct InsertAst {
    pub(crate) table: Table,
    pub(crate) source: InsertSource,
    pub(crate) on_conflict: Option<OnConflict>,
    pub(crate) returning: Option<Projection>,
}

/// Which rows an UPDATE or DELETE affects. Affecting every row is a
/// separate, explicit case, never the absence of a predicate.
#[derive(Clone, Debug, PartialEq)]
pub enum RowFilter {
    Where(Expression),
    AllRows,
}

/// Semantic representation of an UPDATE statement.
#[derive(Clone, Debug, PartialEq)]
pub struct UpdateAst {
    pub(crate) table: Table,
    pub(crate) assignments: Vec<Assignment>,
    pub(crate) from: Vec<Table>,
    pub(crate) filter: RowFilter,
    pub(crate) returning: Option<Projection>,
}

/// Semantic representation of a DELETE statement.
#[derive(Clone, Debug, PartialEq)]
pub struct DeleteAst {
    pub(crate) table: Table,
    pub(crate) using: Vec<Table>,
    pub(crate) filter: RowFilter,
    pub(crate) returning: Option<Projection>,
}
