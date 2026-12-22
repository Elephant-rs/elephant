//! Typed PostgreSQL functions: aggregates, window functions and common
//! scalar functions.
//!
//! Each function lowers into a general function call in the AST; the Rust
//! signature carries the PostgreSQL result type.

use crate::ast::{self, FunctionName};
use crate::schema::PostgresType;
use crate::value::Value;

use super::category::{Boolean, Text};
use super::expression::sealed::Fallback;
use super::{Aggregate, Expression, IntoExpression, Operand, SelectQuery, WindowFunction};

fn call(name: FunctionName, arguments: Vec<ast::Expression>) -> ast::Expression {
    ast::Expression::Function { name, arguments }
}

fn aggregate<T>(name: FunctionName, argument: ast::Expression) -> Aggregate<T> {
    Aggregate::new(call(name, vec![argument]))
}

/// `COUNT(expression)`: the number of rows where the expression is not NULL.
/// PostgreSQL returns `bigint`.
pub fn count<E: IntoExpression>(expression: E) -> Aggregate<i64> {
    aggregate(FunctionName::COUNT, expression.into_expression())
}

/// `COUNT(*)`: the number of rows.
pub fn count_all() -> Aggregate<i64> {
    Aggregate::new(ast::Expression::CountAll)
}

/// `SUM(expression)`. The result type follows PostgreSQL: `smallint` and
/// `integer` sum to `bigint`; `real` and `double precision` keep their type;
/// `bigint` and `numeric` sum to `numeric` (with the `rust_decimal` feature).
///
/// ```compile_fail
/// use elephant::{Table, sum};
/// let users = Table::new("users");
/// let name = users.column::<String>("name");
/// let _invalid = sum(&name);
/// ```
pub fn sum<E>(expression: E) -> Aggregate<<E::SqlType as Summable>::Sum>
where
    E: IntoExpression,
    E::SqlType: Summable,
{
    aggregate(FunctionName::SUM, expression.into_expression())
}

/// `AVG(expression)`. PostgreSQL returns `double precision` for floating-point
/// input and `numeric` for integers and `numeric` (with the `rust_decimal`
/// feature).
pub fn avg<E>(expression: E) -> Aggregate<<E::SqlType as Averageable>::Average>
where
    E: IntoExpression,
    E::SqlType: Averageable,
{
    aggregate(FunctionName::AVG, expression.into_expression())
}

/// `MIN(expression)`, of the same type as its input.
pub fn min<E: IntoExpression>(expression: E) -> Aggregate<E::SqlType> {
    aggregate(FunctionName::MIN, expression.into_expression())
}

/// `MAX(expression)`, of the same type as its input.
pub fn max<E: IntoExpression>(expression: E) -> Aggregate<E::SqlType> {
    aggregate(FunctionName::MAX, expression.into_expression())
}

/// `string_agg(expression, delimiter)`. The delimiter is a parameter.
///
/// Like every aggregate but `count`, it is NULL over no rows: decode it as
/// `Option` when that can happen.
pub fn string_agg<E>(expression: E, delimiter: impl Into<String>) -> Aggregate<String>
where
    E: IntoExpression,
    E::SqlType: Text,
{
    Aggregate::new(call(
        FunctionName::STRING_AGG,
        vec![
            expression.into_expression(),
            ast::Expression::Parameter(Value::Text(delimiter.into())),
        ],
    ))
}

/// `array_agg(expression)`, NULL over no rows.
pub fn array_agg<E: IntoExpression>(expression: E) -> Aggregate<Vec<E::SqlType>> {
    aggregate(FunctionName::ARRAY_AGG, expression.into_expression())
}

/// `bool_and(expression)`: true when every non-NULL input is true; NULL
/// over no rows.
pub fn bool_and<E>(expression: E) -> Aggregate<bool>
where
    E: IntoExpression,
    E::SqlType: Boolean,
{
    aggregate(FunctionName::BOOL_AND, expression.into_expression())
}

/// `bool_or(expression)`: true when any input is true; NULL over no rows.
pub fn bool_or<E>(expression: E) -> Aggregate<bool>
where
    E: IntoExpression,
    E::SqlType: Boolean,
{
    aggregate(FunctionName::BOOL_OR, expression.into_expression())
}

/// `row_number()`, from 1, as a window function.
pub fn row_number() -> WindowFunction<i64> {
    WindowFunction::new(call(FunctionName::ROW_NUMBER, Vec::new()))
}

/// `rank()`, with gaps after ties, as a window function.
pub fn rank() -> WindowFunction<i64> {
    WindowFunction::new(call(FunctionName::RANK, Vec::new()))
}

/// `dense_rank()`, without gaps after ties, as a window function.
pub fn dense_rank() -> WindowFunction<i64> {
    WindowFunction::new(call(FunctionName::DENSE_RANK, Vec::new()))
}

/// `lag(expression)`: the value of the previous row in the window, NULL for
/// the first.
pub fn lag<E>(expression: E) -> WindowFunction<<E::SqlType as PostgresType>::Nullable>
where
    E: IntoExpression,
    E::SqlType: PostgresType,
{
    WindowFunction::new(call(FunctionName::LAG, vec![expression.into_expression()]))
}

/// `lead(expression)`: the value of the next row in the window, NULL for
/// the last.
pub fn lead<E>(expression: E) -> WindowFunction<<E::SqlType as PostgresType>::Nullable>
where
    E: IntoExpression,
    E::SqlType: PostgresType,
{
    WindowFunction::new(call(FunctionName::LEAD, vec![expression.into_expression()]))
}

/// `first_value(expression)` over the window frame.
pub fn first_value<E: IntoExpression>(expression: E) -> WindowFunction<E::SqlType> {
    WindowFunction::new(call(
        FunctionName::FIRST_VALUE,
        vec![expression.into_expression()],
    ))
}

/// `last_value(expression)` over the window frame. With `ORDER BY` in the
/// window, the default frame ends at the current row.
pub fn last_value<E: IntoExpression>(expression: E) -> WindowFunction<E::SqlType> {
    WindowFunction::new(call(
        FunctionName::LAST_VALUE,
        vec![expression.into_expression()],
    ))
}

/// `COALESCE(expression, fallback)`: the expression, or the fallback when it
/// is NULL. The fallback is a value, or a column or expression that is not
/// nullable, so the result is not nullable. Nest calls for more fallbacks.
///
/// ```compile_fail
/// use elephant::{Table, coalesce};
/// let users = Table::new("users");
/// let nickname = users.column::<Option<String>>("nickname");
/// let _invalid = coalesce(&nickname, 7);
/// ```
pub fn coalesce<E, T, F>(expression: E, fallback: F) -> Expression<T>
where
    E: IntoExpression<SqlType = Option<T>>,
    F: Fallback<T>,
{
    Expression::new(call(
        FunctionName::COALESCE,
        vec![expression.into_expression(), fallback.into_fallback()],
    ))
}

/// `NULLIF(expression, value)`: NULL when the two are equal, otherwise the
/// expression.
pub fn nullif<E, V>(expression: E, value: V) -> Expression<<E::SqlType as PostgresType>::Nullable>
where
    E: IntoExpression,
    E::SqlType: PostgresType,
    V: Operand<E::SqlType>,
{
    Expression::new(call(
        FunctionName::NULLIF,
        vec![expression.into_expression(), value.into_operand()],
    ))
}

/// `GREATEST(expression, other)`. PostgreSQL ignores NULL arguments.
pub fn greatest<E, V>(expression: E, other: V) -> Expression<E::SqlType>
where
    E: IntoExpression,
    V: Operand<E::SqlType>,
{
    Expression::new(call(
        FunctionName::GREATEST,
        vec![expression.into_expression(), other.into_operand()],
    ))
}

/// `LEAST(expression, other)`. PostgreSQL ignores NULL arguments.
pub fn least<E, V>(expression: E, other: V) -> Expression<E::SqlType>
where
    E: IntoExpression,
    V: Operand<E::SqlType>,
{
    Expression::new(call(
        FunctionName::LEAST,
        vec![expression.into_expression(), other.into_operand()],
    ))
}

fn text_function<E: IntoExpression, T>(name: FunctionName, expression: E) -> Expression<T> {
    Expression::new(call(name, vec![expression.into_expression()]))
}

/// `lower(text)`.
pub fn lower<E>(expression: E) -> Expression<E::SqlType>
where
    E: IntoExpression,
    E::SqlType: Text,
{
    text_function(FunctionName::LOWER, expression)
}

/// `upper(text)`.
pub fn upper<E>(expression: E) -> Expression<E::SqlType>
where
    E: IntoExpression,
    E::SqlType: Text,
{
    text_function(FunctionName::UPPER, expression)
}

/// `trim(text)`: removes leading and trailing spaces.
pub fn trim<E>(expression: E) -> Expression<E::SqlType>
where
    E: IntoExpression,
    E::SqlType: Text,
{
    text_function(FunctionName::TRIM, expression)
}

/// `length(text)`: the number of characters.
pub fn length<E>(expression: E) -> Expression<<E::SqlType as Text>::Length>
where
    E: IntoExpression,
    E::SqlType: Text,
{
    text_function(FunctionName::LENGTH, expression)
}

/// `now()`: the start time of the current transaction, as `timestamptz`.
#[cfg(feature = "chrono")]
pub fn now() -> Expression<chrono::DateTime<chrono::Utc>> {
    Expression::new(call(FunctionName::NOW, Vec::new()))
}

/// `CURRENT_DATE`, in the session's time zone.
#[cfg(feature = "chrono")]
pub fn current_date() -> Expression<chrono::NaiveDate> {
    Expression::new(ast::Expression::SqlValueFunction(
        ast::SqlValueFunction::CurrentDate,
    ))
}

/// `EXISTS (subquery)`: true when the subquery returns a row.
pub fn exists<O>(query: SelectQuery<O>) -> Expression<bool> {
    Expression::new(ast::Expression::Exists(Box::new(query.ast)))
}

mod sealed {
    pub trait Summable {}
    pub trait Averageable {}
}

/// A type PostgreSQL can `SUM`, with the type of the sum.
///
/// `bigint` sums to `numeric`, and integer averages are `numeric`; those
/// aggregates need the `rust_decimal` feature, which maps `numeric` to
/// `Decimal`.
#[diagnostic::on_unimplemented(message = "`SUM` over `{Self}` is not supported")]
pub trait Summable: sealed::Summable {
    type Sum;
}

/// A type PostgreSQL can `AVG`, with the type of the average.
#[diagnostic::on_unimplemented(message = "`AVG` over `{Self}` is not supported")]
pub trait Averageable: sealed::Averageable {
    type Average;
}

macro_rules! summable {
    ($($input:ty => $sum:ty),+ $(,)?) => {
        $(
            impl sealed::Summable for $input {}

            impl Summable for $input {
                type Sum = $sum;
            }
        )+
    };
}

summable!(i16 => i64, i32 => i64, f32 => f32, f64 => f64);

// `bigint` sums to `numeric`, as do `numeric` values themselves.
#[cfg(feature = "rust_decimal")]
summable!(i64 => rust_decimal::Decimal, rust_decimal::Decimal => rust_decimal::Decimal);

macro_rules! averageable {
    ($($input:ty => $average:ty),+ $(,)?) => {
        $(
            impl sealed::Averageable for $input {}

            impl Averageable for $input {
                type Average = $average;
            }
        )+
    };
}

averageable!(f32 => f64, f64 => f64);

// Integer and `numeric` averages are `numeric`.
#[cfg(feature = "rust_decimal")]
averageable!(
    i16 => rust_decimal::Decimal,
    i32 => rust_decimal::Decimal,
    i64 => rust_decimal::Decimal,
    rust_decimal::Decimal => rust_decimal::Decimal,
);
