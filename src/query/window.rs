//! Aggregates, window functions and the `OVER (...)` window.
//!
//! An [`Aggregate`] is an expression that can also take `FILTER (WHERE ...)`
//! and `OVER (...)`. A [`WindowFunction`] such as `row_number()` exists only
//! with `OVER`, so it has no other use until `over` is called.

use std::fmt;
use std::marker::PhantomData;

use crate::ast::{self, WindowSpec};

use super::expression_list::expression_list;
use super::ordering::order_items;
use super::{Expression, IntoExpressionList, IntoOrderings};

/// An aggregate call, such as `count(...)` or `sum(...)`, producing `T`.
///
/// It is used like any expression, and also accepts `filter` and `over`.
/// An aggregate is not accepted by `where_`, since PostgreSQL does not
/// allow aggregates in `WHERE`:
///
/// ```compile_fail
/// use elephant::{Elephant, Table, bool_and};
/// let users = Table::new("users");
/// let active = users.column::<bool>("active");
/// let _invalid = Elephant::new().select_all().from(users).where_(bool_and(&active));
/// ```
pub struct Aggregate<T> {
    pub(crate) node: ast::Expression,
    marker: PhantomData<fn() -> T>,
}

impl<T> Aggregate<T> {
    pub(crate) fn new(node: ast::Expression) -> Self {
        Self {
            node,
            marker: PhantomData,
        }
    }

    /// `aggregate FILTER (WHERE predicate)`: aggregates only the rows the
    /// predicate accepts.
    pub fn filter(self, predicate: Expression<bool>) -> Self {
        Self::new(ast::Expression::Filter {
            aggregate: Box::new(self.node),
            predicate: Box::new(predicate.node),
        })
    }

    /// `aggregate OVER (window)`: the aggregate as a window function.
    pub fn over(self, window: Window) -> Expression<T> {
        over(self.node, window)
    }
}

impl<T> Clone for Aggregate<T> {
    fn clone(&self) -> Self {
        Self::new(self.node.clone())
    }
}

impl<T> fmt::Debug for Aggregate<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_tuple("Aggregate")
            .field(&self.node)
            .finish()
    }
}

impl<T> From<Aggregate<T>> for Expression<T> {
    fn from(aggregate: Aggregate<T>) -> Self {
        Expression::new(aggregate.node)
    }
}

/// A function that only exists as a window function, such as
/// `row_number()`; `over` turns it into an expression.
///
/// ```compile_fail
/// use elephant::{Elephant, row_number};
/// let _invalid = Elephant::new().select(row_number());
/// ```
pub struct WindowFunction<T> {
    node: ast::Expression,
    marker: PhantomData<fn() -> T>,
}

impl<T> WindowFunction<T> {
    pub(crate) fn new(node: ast::Expression) -> Self {
        Self {
            node,
            marker: PhantomData,
        }
    }

    pub fn over(self, window: Window) -> Expression<T> {
        over(self.node, window)
    }
}

impl<T> Clone for WindowFunction<T> {
    fn clone(&self) -> Self {
        Self::new(self.node.clone())
    }
}

impl<T> fmt::Debug for WindowFunction<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_tuple("WindowFunction")
            .field(&self.node)
            .finish()
    }
}

fn over<T>(function: ast::Expression, window: Window) -> Expression<T> {
    Expression::new(ast::Expression::Window {
        function: Box::new(function),
        window: window.spec,
    })
}

/// The window of `OVER (PARTITION BY ... ORDER BY ...)`. An empty window,
/// `OVER ()`, spans all rows.
///
/// Frame clauses (`ROWS BETWEEN ...`) are not supported; the default frame
/// applies.
#[derive(Clone, Debug, Default)]
pub struct Window {
    spec: WindowSpec,
}

impl Window {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn partition_by<L: IntoExpressionList>(mut self, expressions: L) -> Self {
        self.spec.partition_by = expression_list(expressions);
        self
    }

    pub fn order_by<L: IntoOrderings>(mut self, orderings: L) -> Self {
        self.spec.order_by = order_items(orderings);
        self
    }
}
