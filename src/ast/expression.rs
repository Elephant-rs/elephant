use crate::schema::{Identifier, SqlType, Table};
use crate::value::Value;

use super::{OrderItem, SelectAst};

/// A column qualified by the table, or table alias, it is read from.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ColumnRef {
    pub(crate) table: Table,
    pub(crate) name: Identifier,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Comparison {
    Eq,
    Ne,
    Gt,
    Gte,
    Lt,
    Lte,
    IsDistinctFrom,
    IsNotDistinctFrom,
}

/// `ANY` or `ALL` over an array.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Quantifier {
    Any,
    All,
}

/// Infix operators that produce a value rather than a truth value, and the
/// JSONB operators.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinaryOperator {
    Add,
    Subtract,
    Multiply,
    Divide,
    Modulo,
    /// `||`
    Concat,
    /// `->`
    JsonGet,
    /// `->>`
    JsonGetText,
    /// `#>`
    JsonPath,
    /// `#>>`
    JsonPathText,
    /// `@>`
    Contains,
    /// `<@`
    ContainedBy,
    /// `?`
    HasKey,
    /// `?|`
    HasAnyKey,
    /// `?&`
    HasAllKeys,
}

/// SQL functions written without parentheses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SqlValueFunction {
    CurrentDate,
}

/// The `OVER (...)` clause of a window function.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct WindowSpec {
    pub(crate) partition_by: Vec<Expression>,
    pub(crate) order_by: Vec<OrderItem>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Logical {
    And,
    Or,
}

/// The name of a PostgreSQL function known to Elephant.
///
/// Only Elephant itself creates function names, so a function call can never
/// carry arbitrary SQL text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FunctionName(&'static str);

impl FunctionName {
    pub(crate) const COUNT: Self = Self("COUNT");
    pub(crate) const SUM: Self = Self("SUM");
    pub(crate) const AVG: Self = Self("AVG");
    pub(crate) const MIN: Self = Self("MIN");
    pub(crate) const MAX: Self = Self("MAX");
    pub(crate) const COALESCE: Self = Self("COALESCE");
    pub(crate) const NULLIF: Self = Self("NULLIF");
    pub(crate) const GREATEST: Self = Self("GREATEST");
    pub(crate) const LEAST: Self = Self("LEAST");
    pub(crate) const LOWER: Self = Self("lower");
    pub(crate) const UPPER: Self = Self("upper");
    pub(crate) const LENGTH: Self = Self("length");
    pub(crate) const TRIM: Self = Self("trim");
    #[cfg_attr(not(feature = "chrono"), allow(dead_code))]
    pub(crate) const NOW: Self = Self("now");
    pub(crate) const ROW_NUMBER: Self = Self("row_number");
    pub(crate) const RANK: Self = Self("rank");
    pub(crate) const DENSE_RANK: Self = Self("dense_rank");
    pub(crate) const LAG: Self = Self("lag");
    pub(crate) const LEAD: Self = Self("lead");
    pub(crate) const FIRST_VALUE: Self = Self("first_value");
    pub(crate) const LAST_VALUE: Self = Self("last_value");
    pub(crate) const STRING_AGG: Self = Self("string_agg");
    pub(crate) const ARRAY_AGG: Self = Self("array_agg");
    pub(crate) const BOOL_AND: Self = Self("bool_and");
    pub(crate) const BOOL_OR: Self = Self("bool_or");
    #[cfg_attr(not(feature = "serde_json"), allow(dead_code))]
    pub(crate) const JSONB_BUILD_OBJECT: Self = Self("jsonb_build_object");
    #[cfg_attr(not(feature = "serde_json"), allow(dead_code))]
    pub(crate) const JSONB_AGG: Self = Self("jsonb_agg");

    pub(crate) const fn as_str(self) -> &'static str {
        self.0
    }
}

/// Semantic representation of a SQL expression. It contains no SQL text.
#[derive(Clone, Debug, PartialEq)]
pub enum Expression {
    Column(ColumnRef),
    /// `EXCLUDED."column"`: the row proposed for insertion, inside
    /// `ON CONFLICT DO UPDATE`.
    Excluded(Identifier),
    Parameter(Value),
    Comparison {
        operator: Comparison,
        left: Box<Expression>,
        right: Box<Expression>,
    },
    Logical {
        operator: Logical,
        left: Box<Expression>,
        right: Box<Expression>,
    },
    IsNull {
        operand: Box<Expression>,
        negated: bool,
    },
    Like {
        operand: Box<Expression>,
        pattern: Box<Expression>,
        case_insensitive: bool,
    },
    InList {
        operand: Box<Expression>,
        values: Vec<Expression>,
    },
    InSubquery {
        operand: Box<Expression>,
        query: Box<SelectAst>,
    },
    Function {
        name: FunctionName,
        arguments: Vec<Expression>,
    },
    /// `COUNT(*)`: the number of rows, NULL or not.
    CountAll,
    SqlValueFunction(SqlValueFunction),
    Not(Box<Expression>),
    Between {
        operand: Box<Expression>,
        low: Box<Expression>,
        high: Box<Expression>,
    },
    Exists(Box<SelectAst>),
    /// A subquery used as a value. It yields NULL when it returns no row.
    Subquery(Box<SelectAst>),
    /// `operand operator ANY (array)` or `ALL (array)`.
    Quantified {
        operand: Box<Expression>,
        operator: Comparison,
        quantifier: Quantifier,
        array: Box<Expression>,
    },
    Binary {
        operator: BinaryOperator,
        left: Box<Expression>,
        right: Box<Expression>,
    },
    Cast {
        operand: Box<Expression>,
        target: SqlType,
    },
    Case {
        branches: Vec<(Expression, Expression)>,
        otherwise: Option<Box<Expression>>,
    },
    /// `aggregate FILTER (WHERE predicate)`.
    Filter {
        aggregate: Box<Expression>,
        predicate: Box<Expression>,
    },
    /// `function OVER (window)`.
    Window {
        function: Box<Expression>,
        window: WindowSpec,
    },
}
