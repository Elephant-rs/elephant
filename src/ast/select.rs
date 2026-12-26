use crate::schema::{Identifier, Table};

use super::{DeleteAst, Expression, InsertAst, UpdateAst};

/// A nonnegative integer used by LIMIT and OFFSET.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NonNegative(u64);

impl NonNegative {
    pub(crate) const fn new(value: u64) -> Self {
        Self(value)
    }

    pub(crate) const fn get(self) -> u64 {
        self.0
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SelectItem {
    pub(crate) expression: Expression,
    pub(crate) alias: Option<Identifier>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Projection {
    All,
    Items(Vec<SelectItem>),
    /// The items followed by `*`, as in `SELECT "posts"."user_id", *`.
    ItemsAndAll(Vec<SelectItem>),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Distinct {
    Rows,
    On(Vec<Expression>),
}

/// An item of `FROM` or `JOIN`.
#[derive(Clone, Debug, PartialEq)]
pub enum TableSource {
    Table(Table),
    /// A derived table, `(SELECT ...) AS alias (columns)`, optionally
    /// `LATERAL`. `columns` is empty for `SELECT *`.
    Subquery {
        query: Box<SelectAst>,
        alias: Identifier,
        columns: Vec<Identifier>,
        lateral: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JoinKind {
    Inner,
    Left,
    Right,
    Full,
    Cross,
}

#[derive(Clone, Debug, PartialEq)]
pub enum JoinCondition {
    On(Expression),
    Using(Vec<Identifier>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Join {
    pub(crate) kind: JoinKind,
    pub(crate) source: TableSource,
    /// `None` only for `CROSS JOIN`.
    pub(crate) condition: Option<JoinCondition>,
}

/// The statement a common table expression names.
#[derive(Clone, Debug, PartialEq)]
pub enum CteQuery {
    Select(Box<SelectAst>),
    Insert(Box<InsertAst>),
    Update(Box<UpdateAst>),
    Delete(Box<DeleteAst>),
    /// `base UNION ALL recursive`, where `recursive` refers to the CTE.
    Recursive {
        base: Box<SelectAst>,
        recursive: Box<SelectAst>,
    },
}

/// `name (columns) AS (query)` in a `WITH` clause. `columns` is empty when
/// the query projects `*`.
#[derive(Clone, Debug, PartialEq)]
pub struct CommonTableExpression {
    pub(crate) name: Identifier,
    pub(crate) columns: Vec<Identifier>,
    pub(crate) query: CteQuery,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SetOperator {
    Union,
    UnionAll,
    Intersect,
    Except,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LockStrength {
    Update,
    NoKeyUpdate,
    Share,
    KeyShare,
}

/// `FOR UPDATE [OF ...] [NOWAIT | SKIP LOCKED]` and the other strengths, as
/// requested: the compiler rejects a clause without a strength and one with
/// both `NOWAIT` and `SKIP LOCKED`.
#[derive(Clone, Debug, PartialEq)]
pub struct LockClause {
    pub(crate) strength: Option<LockStrength>,
    pub(crate) of: Vec<Table>,
    pub(crate) nowait: bool,
    pub(crate) skip_locked: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Asc,
    Desc,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Nulls {
    First,
    Last,
}

#[derive(Clone, Debug, PartialEq)]
pub struct OrderItem {
    pub(crate) expression: Expression,
    pub(crate) direction: Direction,
    pub(crate) nulls: Option<Nulls>,
}

/// Semantic representation of a SELECT query. It contains no SQL text.
#[derive(Clone, Debug, PartialEq)]
pub struct SelectAst {
    pub(crate) with: Vec<CommonTableExpression>,
    pub(crate) distinct: Option<Distinct>,
    pub(crate) projection: Projection,
    pub(crate) from: Option<TableSource>,
    pub(crate) joins: Vec<Join>,
    pub(crate) selection: Option<Expression>,
    pub(crate) group_by: Vec<Expression>,
    pub(crate) having: Option<Expression>,
    pub(crate) order_by: Vec<OrderItem>,
    pub(crate) limit: Option<NonNegative>,
    pub(crate) offset: Option<NonNegative>,
    /// Queries combined with this one by `UNION` and the other set
    /// operators. `order_by`, `limit` and `offset` apply to the result.
    pub(crate) compound: Vec<(SetOperator, SelectAst)>,
    pub(crate) locking: Vec<LockClause>,
}

impl SelectAst {
    pub(crate) fn new(projection: Projection) -> Self {
        Self {
            with: Vec::new(),
            distinct: None,
            projection,
            from: None,
            joins: Vec::new(),
            selection: None,
            group_by: Vec::new(),
            having: None,
            order_by: Vec::new(),
            limit: None,
            offset: None,
            compound: Vec::new(),
            locking: Vec::new(),
        }
    }
}
