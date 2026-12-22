use std::fmt;
use std::marker::PhantomData;

use crate::ast::{
    self, BinaryOperator, ColumnRef, Comparison, Direction, Logical, OrderItem, Quantifier,
};
use crate::schema::{Column, Identifier, PostgresType};
use crate::value::{ColumnValue, Value};

use super::category::{Numeric, Text};
use super::{Aggregate, Aliased, Ordering, SelectQuery};

/// A typed SQL expression.
///
/// `T` is the Rust type of the value the expression produces. Predicates, such
/// as comparisons, are `Expression<bool>` and are the only expressions that
/// can be combined with `and` and `or` or used in `WHERE`, `HAVING` and `ON`.
///
/// Comparing an expression with a value of another type does not compile:
///
/// ```compile_fail
/// use elephant::{Table, count};
/// let posts = Table::new("posts");
/// let id = posts.column::<i32>("id");
/// let _invalid = count(&id).gt("two");
/// ```
pub struct Expression<T> {
    pub(crate) node: ast::Expression,
    marker: PhantomData<fn() -> T>,
}

impl<T> Expression<T> {
    pub(crate) fn new(node: ast::Expression) -> Self {
        Self {
            node,
            marker: PhantomData,
        }
    }
}

impl<T> Clone for Expression<T> {
    fn clone(&self) -> Self {
        Self::new(self.node.clone())
    }
}

impl<T> fmt::Debug for Expression<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_tuple("Expression")
            .field(&self.node)
            .finish()
    }
}

/// `NOT predicate`, written `!predicate`.
impl std::ops::Not for Expression<bool> {
    type Output = Self;

    fn not(self) -> Self {
        Self::new(ast::Expression::Not(Box::new(self.node)))
    }
}

impl Expression<bool> {
    pub fn and(self, other: Self) -> Self {
        Self::new(ast::Expression::Logical {
            operator: Logical::And,
            left: Box::new(self.node),
            right: Box::new(other.node),
        })
    }

    pub fn or(self, other: Self) -> Self {
        Self::new(ast::Expression::Logical {
            operator: Logical::Or,
            left: Box::new(self.node),
            right: Box::new(other.node),
        })
    }
}

pub(crate) mod sealed {
    pub trait IntoExpression {
        fn into_expression(self) -> crate::ast::Expression;
    }

    pub trait Operand<T> {
        fn into_operand(self) -> crate::ast::Expression;
    }

    /// A value, or a column or expression of exactly `T` (never nullable
    /// when `T` is not), as the last argument of `COALESCE`.
    pub trait Fallback<T> {
        fn into_fallback(self) -> crate::ast::Expression;
    }
}

impl<T, V: ColumnValue<T>> sealed::Fallback<T> for V {
    fn into_fallback(self) -> ast::Expression {
        ast::Expression::Parameter(self.into_value())
    }
}

macro_rules! expression_fallback {
    ($($type:ty),+ $(,)?) => {
        $(
            impl<T> sealed::Fallback<T> for $type {
                fn into_fallback(self) -> ast::Expression {
                    sealed::IntoExpression::into_expression(self)
                }
            }
        )+
    };
}

expression_fallback!(Column<T>, &Column<T>, Expression<T>, &Expression<T>);

/// A typed column or expression usable wherever Elephant expects an expression.
pub trait IntoExpression: sealed::IntoExpression {
    /// The Rust type of the value the expression produces.
    type SqlType;
}

impl<T> sealed::IntoExpression for &Column<T> {
    fn into_expression(self) -> ast::Expression {
        ast::Expression::Column(ColumnRef {
            table: self.table.clone(),
            name: self.name.clone(),
        })
    }
}

impl<T> IntoExpression for &Column<T> {
    type SqlType = T;
}

impl<T> sealed::IntoExpression for Column<T> {
    fn into_expression(self) -> ast::Expression {
        ast::Expression::Column(ColumnRef {
            table: self.table,
            name: self.name,
        })
    }
}

impl<T> IntoExpression for Column<T> {
    type SqlType = T;
}

impl<T> sealed::IntoExpression for &Expression<T> {
    fn into_expression(self) -> ast::Expression {
        self.node.clone()
    }
}

impl<T> IntoExpression for &Expression<T> {
    type SqlType = T;
}

impl<T> sealed::IntoExpression for Expression<T> {
    fn into_expression(self) -> ast::Expression {
        self.node
    }
}

impl<T> IntoExpression for Expression<T> {
    type SqlType = T;
}

impl<T> sealed::IntoExpression for &Aggregate<T> {
    fn into_expression(self) -> ast::Expression {
        self.node.clone()
    }
}

impl<T> IntoExpression for &Aggregate<T> {
    type SqlType = T;
}

impl<T> sealed::IntoExpression for Aggregate<T> {
    fn into_expression(self) -> ast::Expression {
        self.node
    }
}

impl<T> IntoExpression for Aggregate<T> {
    type SqlType = T;
}

/// The right-hand side of a comparison with an expression of type `T`.
///
/// A Rust value becomes a PostgreSQL parameter; a column or expression is
/// compared directly and creates no parameter.
///
/// ```compile_fail
/// use elephant::Table;
/// let users = Table::new("users");
/// let age = users.column::<i32>("age");
/// let _invalid = age.eq("eighteen");
/// ```
///
/// ```compile_fail
/// use elephant::Table;
/// let users = Table::new("users");
/// let id = users.column::<i32>("id");
/// let email = users.column::<String>("email");
/// let _invalid = id.eq(&email);
/// ```
///
/// A nullable column compares with values of its inner type, never with
/// `None`; use `is_null` to test for NULL:
///
/// ```
/// use elephant::Table;
/// let users = Table::new("users");
/// let manager = users.column::<Option<i32>>("manager_id");
/// let _valid = manager.eq(7);
/// ```
///
/// ```compile_fail
/// use elephant::Table;
/// let users = Table::new("users");
/// let manager = users.column::<Option<i32>>("manager_id");
/// let _invalid = manager.eq(None);
/// ```
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot be compared with an expression of type `{T}`",
    label = "expected a `{T}` value, column or expression"
)]
pub trait Operand<T>: sealed::Operand<T> {}

impl<T, V> sealed::Operand<T> for V
where
    V: ColumnValue<T>,
{
    fn into_operand(self) -> ast::Expression {
        ast::Expression::Parameter(self.into_value())
    }
}

impl<T, V> Operand<T> for V where V: ColumnValue<T> {}

macro_rules! expression_operand {
    ($($type:ty),+ $(,)?) => {
        $(
            impl<T> sealed::Operand<T> for $type {
                fn into_operand(self) -> ast::Expression {
                    sealed::IntoExpression::into_expression(self)
                }
            }

            impl<T> Operand<T> for $type {}
        )+
    };
}

expression_operand!(
    Column<T>,
    &Column<T>,
    Expression<T>,
    &Expression<T>,
    Aggregate<T>,
    &Aggregate<T>,
);

/// Nullable and non-nullable expressions of the same type compare with each
/// other, as `"posts"."author_id" = "users"."id"` does in SQL.
macro_rules! nullable_operand {
    ($($type:ty => $nullable:ty),+ $(,)?) => {
        $(
            impl<T> sealed::Operand<Option<T>> for $type {
                fn into_operand(self) -> ast::Expression {
                    sealed::IntoExpression::into_expression(self)
                }
            }

            impl<T> Operand<Option<T>> for $type {}

            impl<T> sealed::Operand<T> for $nullable {
                fn into_operand(self) -> ast::Expression {
                    sealed::IntoExpression::into_expression(self)
                }
            }

            impl<T> Operand<T> for $nullable {}
        )+
    };
}

nullable_operand!(
    Column<T> => Column<Option<T>>,
    &Column<T> => &Column<Option<T>>,
    Expression<T> => Expression<Option<T>>,
    &Expression<T> => &Expression<Option<T>>,
    Aggregate<T> => Aggregate<Option<T>>,
    &Aggregate<T> => &Aggregate<Option<T>>,
);

fn compare<V: Operand<T>, T>(
    left: ast::Expression,
    operator: Comparison,
    right: V,
) -> Expression<bool> {
    Expression::new(ast::Expression::Comparison {
        operator,
        left: Box::new(left),
        right: Box::new(right.into_operand()),
    })
}

fn binary<T, V: Operand<T>, R>(
    left: ast::Expression,
    operator: BinaryOperator,
    right: V,
) -> Expression<R> {
    Expression::new(ast::Expression::Binary {
        operator,
        left: Box::new(left),
        right: Box::new(right.into_operand()),
    })
}

fn quantified<T, V: Operand<Vec<T>>>(
    left: ast::Expression,
    operator: Comparison,
    quantifier: Quantifier,
    array: V,
) -> Expression<bool> {
    Expression::new(ast::Expression::Quantified {
        operand: Box::new(left),
        operator,
        quantifier,
        array: Box::new(array.into_operand()),
    })
}

fn like(left: ast::Expression, pattern: String, case_insensitive: bool) -> Expression<bool> {
    Expression::new(ast::Expression::Like {
        operand: Box::new(left),
        pattern: Box::new(ast::Expression::Parameter(Value::Text(pattern))),
        case_insensitive,
    })
}

macro_rules! typed_operations {
    ($type:ident) => {
        impl<T> $type<T> {
            pub(crate) fn node(&self) -> ast::Expression {
                sealed::IntoExpression::into_expression(self)
            }

            pub fn eq<V: Operand<T>>(&self, other: V) -> Expression<bool> {
                compare(self.node(), Comparison::Eq, other)
            }

            pub fn ne<V: Operand<T>>(&self, other: V) -> Expression<bool> {
                compare(self.node(), Comparison::Ne, other)
            }

            pub fn gt<V: Operand<T>>(&self, other: V) -> Expression<bool> {
                compare(self.node(), Comparison::Gt, other)
            }

            pub fn gte<V: Operand<T>>(&self, other: V) -> Expression<bool> {
                compare(self.node(), Comparison::Gte, other)
            }

            pub fn lt<V: Operand<T>>(&self, other: V) -> Expression<bool> {
                compare(self.node(), Comparison::Lt, other)
            }

            pub fn lte<V: Operand<T>>(&self, other: V) -> Expression<bool> {
                compare(self.node(), Comparison::Lte, other)
            }

            /// `IS DISTINCT FROM`: like `<>`, but NULL is a value, so it
            /// never produces NULL.
            pub fn is_distinct_from<V: Operand<T>>(&self, other: V) -> Expression<bool> {
                compare(self.node(), Comparison::IsDistinctFrom, other)
            }

            /// `IS NOT DISTINCT FROM`: like `=`, but NULL equals NULL.
            pub fn is_not_distinct_from<V: Operand<T>>(&self, other: V) -> Expression<bool> {
                compare(self.node(), Comparison::IsNotDistinctFrom, other)
            }

            /// `BETWEEN low AND high`, both bounds included.
            pub fn between<L: Operand<T>, H: Operand<T>>(
                &self,
                low: L,
                high: H,
            ) -> Expression<bool> {
                Expression::new(ast::Expression::Between {
                    operand: Box::new(self.node()),
                    low: Box::new(low.into_operand()),
                    high: Box::new(high.into_operand()),
                })
            }

            /// `= ANY ($1)`, with the whole list bound as one array
            /// parameter.
            ///
            /// Unlike `in_`, the SQL text does not grow with the list, so a
            /// single prepared statement serves lists of any length, and
            /// there is no limit on the number of elements. An empty array
            /// matches no row.
            pub fn eq_any<V: Operand<Vec<T>>>(&self, array: V) -> Expression<bool> {
                quantified(self.node(), Comparison::Eq, Quantifier::Any, array)
            }

            /// `<> ALL ($1)`: true when the value differs from every
            /// element. An empty array matches every row.
            pub fn ne_all<V: Operand<Vec<T>>>(&self, array: V) -> Expression<bool> {
                quantified(self.node(), Comparison::Ne, Quantifier::All, array)
            }

            /// `CAST(expression AS type)`, to the PostgreSQL type of `U`.
            ///
            /// The target is always a type Elephant knows; casting to
            /// arbitrary SQL text is not possible.
            pub fn cast<U: PostgresType>(&self) -> Expression<U> {
                Expression::new(ast::Expression::Cast {
                    operand: Box::new(self.node()),
                    target: U::SQL_TYPE,
                })
            }

            /// `IS NULL`. SQL comparisons with NULL never produce true, so
            /// NULL checks have their own predicates.
            pub fn is_null(&self) -> Expression<bool> {
                Expression::new(ast::Expression::IsNull {
                    operand: Box::new(self.node()),
                    negated: false,
                })
            }

            /// `IS NOT NULL`.
            pub fn is_not_null(&self) -> Expression<bool> {
                Expression::new(ast::Expression::IsNull {
                    operand: Box::new(self.node()),
                    negated: true,
                })
            }

            /// `IN ($1, $2, ...)`, binding every value in iteration order.
            ///
            /// An empty list compiles to `FALSE`, which is what PostgreSQL
            /// produces for `= ANY` over an empty array: no row matches.
            pub fn in_<I>(&self, values: I) -> Expression<bool>
            where
                I: IntoIterator,
                I::Item: ColumnValue<T>,
            {
                Expression::new(ast::Expression::InList {
                    operand: Box::new(self.node()),
                    values: values
                        .into_iter()
                        .map(|value| ast::Expression::Parameter(value.into_value()))
                        .collect(),
                })
            }

            /// `IN (SELECT ...)`. The subquery must project a single
            /// expression of the same type.
            ///
            /// ```compile_fail
            /// use elephant::{Elephant, Table};
            /// let db = Elephant::new();
            /// let users = Table::new("users");
            /// let posts = Table::new("posts");
            /// let id = users.column::<i32>("id");
            /// let user_id = posts.column::<i32>("user_id");
            /// let title = posts.column::<String>("title");
            /// let _invalid = id.in_subquery(db.select((&user_id, &title)).from(posts));
            /// ```
            pub fn in_subquery(&self, query: SelectQuery<T>) -> Expression<bool> {
                Expression::new(ast::Expression::InSubquery {
                    operand: Box::new(self.node()),
                    query: Box::new(query.ast),
                })
            }

            pub fn asc(&self) -> Ordering {
                Ordering::new(OrderItem {
                    expression: self.node(),
                    direction: Direction::Asc,
                    nulls: None,
                })
            }

            pub fn desc(&self) -> Ordering {
                Ordering::new(OrderItem {
                    expression: self.node(),
                    direction: Direction::Desc,
                    nulls: None,
                })
            }

            /// Names this expression in a projection, as in `... AS "alias"`.
            pub fn alias(&self, alias: impl Into<String>) -> Aliased<T> {
                Aliased::new(self.node(), Identifier::new(alias))
            }
        }

        impl<T: Numeric> $type<T> {
            /// `+`. Both sides have the same numeric type, as PostgreSQL
            /// requires without casts.
            ///
            /// ```compile_fail
            /// use elephant::Table;
            /// let orders = Table::new("orders");
            /// let quantity = orders.column::<i32>("quantity");
            /// let _invalid = quantity.add(1.5);
            /// ```
            pub fn add<V: Operand<T>>(&self, other: V) -> Expression<T> {
                binary(self.node(), BinaryOperator::Add, other)
            }

            /// `-`.
            pub fn sub<V: Operand<T>>(&self, other: V) -> Expression<T> {
                binary(self.node(), BinaryOperator::Subtract, other)
            }

            /// `*`.
            pub fn mul<V: Operand<T>>(&self, other: V) -> Expression<T> {
                binary(self.node(), BinaryOperator::Multiply, other)
            }

            /// `/`. Integer division truncates, as in PostgreSQL; dividing
            /// by zero is a database error.
            pub fn div<V: Operand<T>>(&self, other: V) -> Expression<T> {
                binary(self.node(), BinaryOperator::Divide, other)
            }

            /// `%`, the remainder.
            pub fn rem<V: Operand<T>>(&self, other: V) -> Expression<T> {
                binary(self.node(), BinaryOperator::Modulo, other)
            }
        }

        impl<T: Text> $type<T> {
            /// `||`, text concatenation. NULL on either side gives NULL.
            pub fn concat<V: Operand<T>>(&self, other: V) -> Expression<T> {
                binary(self.node(), BinaryOperator::Concat, other)
            }
        }

        impl $type<Option<String>> {
            /// `LIKE` on a nullable text expression. NULL never matches.
            pub fn like(&self, pattern: impl Into<String>) -> Expression<bool> {
                like(self.node(), pattern.into(), false)
            }

            /// `ILIKE` on a nullable text expression. NULL never matches.
            pub fn ilike(&self, pattern: impl Into<String>) -> Expression<bool> {
                like(self.node(), pattern.into(), true)
            }
        }

        impl $type<String> {
            /// `LIKE`. The pattern is bound as a parameter.
            ///
            /// ```compile_fail
            /// use elephant::Table;
            /// let users = Table::new("users");
            /// let age = users.column::<i32>("age");
            /// let _invalid = age.like("1%");
            /// ```
            pub fn like(&self, pattern: impl Into<String>) -> Expression<bool> {
                like(self.node(), pattern.into(), false)
            }

            /// PostgreSQL `ILIKE`, a case-insensitive `LIKE`. The pattern is
            /// bound as a parameter.
            ///
            /// ```compile_fail
            /// use elephant::Table;
            /// let users = Table::new("users");
            /// let age = users.column::<i32>("age");
            /// let _invalid = age.ilike("%18%");
            /// ```
            pub fn ilike(&self, pattern: impl Into<String>) -> Expression<bool> {
                like(self.node(), pattern.into(), true)
            }
        }
    };
}

typed_operations!(Column);
typed_operations!(Expression);
typed_operations!(Aggregate);
