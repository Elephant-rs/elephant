use std::fmt;

use crate::ast;
use crate::schema::Column;
use crate::value::{ColumnValue, Value};

use super::Expression;
use super::Operand;

mod sealed {
    pub trait Assign<T> {
        fn into_assigned(self) -> crate::ast::Expression;
    }

    pub trait IntoAssignments {
        fn into_assignments(self) -> Vec<crate::ast::Assignment>;
    }
}

/// A value, column or expression that can be written into a column of type
/// `T`: everything that can be compared with it and, for a nullable column,
/// `None`.
///
/// ```
/// use elephant::Table;
/// let users = Table::new("users");
/// let nickname = users.column::<Option<String>>("nickname");
/// let _clear = nickname.set(None);
/// let _rename = nickname.set("Ana");
/// ```
///
/// A plain column cannot be set to `None`, nor to a value of another type:
///
/// ```compile_fail
/// use elephant::Table;
/// let users = Table::new("users");
/// let age = users.column::<i32>("age");
/// let _invalid = age.set(None);
/// ```
///
/// ```compile_fail
/// use elephant::Table;
/// let users = Table::new("users");
/// let age = users.column::<i32>("age");
/// let _invalid = age.set("ten");
/// ```
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot be assigned to a column of type `{T}`",
    label = "expected a `{T}` value, column or expression"
)]
pub trait Assign<T>: sealed::Assign<T> {}

impl<T, V: Operand<T>> sealed::Assign<T> for V {
    fn into_assigned(self) -> ast::Expression {
        self.into_operand()
    }
}

impl<T, V: Operand<T>> Assign<T> for V {}

/// `None` writes NULL into a nullable column. Only `Option<T>` itself is
/// accepted so that `set(None)` needs no type annotation.
impl<T: ColumnValue<T>> sealed::Assign<Option<T>> for Option<T> {
    fn into_assigned(self) -> ast::Expression {
        ast::Expression::Parameter(match self {
            Some(value) => value.into_value(),
            None => Value::Null,
        })
    }
}

impl<T: ColumnValue<T>> Assign<Option<T>> for Option<T> {}

/// `"column" = value`, used by `INSERT ... VALUES`, `UPDATE ... SET` and
/// `ON CONFLICT DO UPDATE SET`. Created with [`Column::set`].
#[derive(Clone)]
pub struct Assignment {
    pub(crate) node: ast::Assignment,
}

impl fmt::Debug for Assignment {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_tuple("Assignment")
            .field(&self.node)
            .finish()
    }
}

impl<T> Column<T> {
    /// Assigns a value, column or expression of the column's type. Values
    /// become parameters.
    pub fn set<V: Assign<T>>(&self, value: V) -> Assignment {
        Assignment {
            node: ast::Assignment {
                column: self.name.clone(),
                value: sealed::Assign::into_assigned(value),
            },
        }
    }
}

/// PostgreSQL's `EXCLUDED."column"` inside `ON CONFLICT DO UPDATE`: the value
/// the conflicting `INSERT` proposed for the column, of the column's type.
///
/// ```compile_fail
/// use elephant::{Table, excluded};
/// let users = Table::new("users");
/// let name = users.column::<String>("name");
/// let age = users.column::<i32>("age");
/// let _invalid = age.set(excluded(&name));
/// ```
pub fn excluded<T>(column: &Column<T>) -> Expression<T> {
    Expression::new(ast::Expression::Excluded(column.name.clone()))
}

/// One assignment, a tuple of assignments or a `Vec` of them.
pub trait IntoAssignments: sealed::IntoAssignments {}

impl sealed::IntoAssignments for Assignment {
    fn into_assignments(self) -> Vec<ast::Assignment> {
        vec![self.node]
    }
}

impl IntoAssignments for Assignment {}

impl sealed::IntoAssignments for Vec<Assignment> {
    fn into_assignments(self) -> Vec<ast::Assignment> {
        self.into_iter().map(|assignment| assignment.node).collect()
    }
}

impl IntoAssignments for Vec<Assignment> {}

macro_rules! tuple_assignments {
    ($($item:ident),+) => {
        impl sealed::IntoAssignments for ($(tuple_assignments!(@assignment $item),)+) {
            #[allow(non_snake_case)]
            fn into_assignments(self) -> Vec<ast::Assignment> {
                let ($($item,)+) = self;
                vec![$($item.node),+]
            }
        }

        impl IntoAssignments for ($(tuple_assignments!(@assignment $item),)+) {}
    };
    (@assignment $item:ident) => { Assignment };
}

tuple_assignments!(A, B);
tuple_assignments!(A, B, C);
tuple_assignments!(A, B, C, D);
tuple_assignments!(A, B, C, D, E);
tuple_assignments!(A, B, C, D, E, F);
tuple_assignments!(A, B, C, D, E, F, G);
tuple_assignments!(A, B, C, D, E, F, G, H);
tuple_assignments!(A, B, C, D, E, F, G, H, I);
tuple_assignments!(A, B, C, D, E, F, G, H, I, J);
tuple_assignments!(A, B, C, D, E, F, G, H, I, J, K);
tuple_assignments!(A, B, C, D, E, F, G, H, I, J, K, L);

pub(crate) fn assignments_of<A: IntoAssignments>(assignments: A) -> Vec<ast::Assignment> {
    sealed::IntoAssignments::into_assignments(assignments)
}
