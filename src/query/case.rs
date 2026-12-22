use std::fmt;
use std::marker::PhantomData;

use crate::ast;
use crate::schema::PostgresType;

use super::{Expression, Operand};

/// `CASE WHEN ... THEN ... [ELSE ...] END`, started with [`case_when`].
///
/// Every result has the type `T`. Finishing with `otherwise` gives an
/// `Expression<T>`; finishing with `end`, without `ELSE`, gives a nullable
/// expression, since no matching branch produces NULL.
pub struct Case<T> {
    branches: Vec<(ast::Expression, ast::Expression)>,
    marker: PhantomData<fn() -> T>,
}

/// `CASE WHEN condition THEN result`. Name `T` when the result alone does
/// not determine it, as in `case_when::<i32, _>(...)`.
///
/// ```compile_fail
/// use elephant::{Table, case_when};
/// let users = Table::new("users");
/// let age = users.column::<i32>("age");
/// let _invalid = case_when::<String, _>(age.gt(17), "adult").when(age.gt(12), 13);
/// ```
pub fn case_when<T, V: Operand<T>>(condition: Expression<bool>, result: V) -> Case<T> {
    Case {
        branches: Vec::new(),
        marker: PhantomData,
    }
    .when(condition, result)
}

impl<T> Case<T> {
    pub fn when<V: Operand<T>>(mut self, condition: Expression<bool>, result: V) -> Self {
        self.branches.push((condition.node, result.into_operand()));
        self
    }

    /// `ELSE result END`.
    pub fn otherwise<V: Operand<T>>(self, result: V) -> Expression<T> {
        Expression::new(ast::Expression::Case {
            branches: self.branches,
            otherwise: Some(Box::new(result.into_operand())),
        })
    }

    /// `END` without `ELSE`: NULL when no condition holds.
    pub fn end(self) -> Expression<T::Nullable>
    where
        T: PostgresType,
    {
        Expression::new(ast::Expression::Case {
            branches: self.branches,
            otherwise: None,
        })
    }
}

impl<T> Clone for Case<T> {
    fn clone(&self) -> Self {
        Self {
            branches: self.branches.clone(),
            marker: PhantomData,
        }
    }
}

impl<T> fmt::Debug for Case<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Case")
            .field("branches", &self.branches)
            .finish()
    }
}
