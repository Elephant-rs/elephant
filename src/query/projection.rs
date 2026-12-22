use std::fmt;
use std::marker::PhantomData;

use crate::ast::{self, SelectItem};
use crate::schema::Identifier;

use super::IntoExpression;

/// An expression named in a projection, as in `COUNT("posts"."id") AS "post_count"`.
pub struct Aliased<T> {
    item: SelectItem,
    marker: PhantomData<fn() -> T>,
}

impl<T> Aliased<T> {
    pub(crate) fn new(expression: ast::Expression, alias: Identifier) -> Self {
        Self {
            item: SelectItem {
                expression,
                alias: Some(alias),
            },
            marker: PhantomData,
        }
    }
}

impl<T> Clone for Aliased<T> {
    fn clone(&self) -> Self {
        Self {
            item: self.item.clone(),
            marker: PhantomData,
        }
    }
}

impl<T> fmt::Debug for Aliased<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_tuple("Aliased").field(&self.item).finish()
    }
}

/// The projection type of `SELECT *`, whose columns are not known statically.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AllColumns;

/// The row type of a mutation without `RETURNING`: it produces no rows, so
/// it can only be executed with `execute`.
///
/// ```compile_fail
/// use elephant::{Database, Elephant, Table};
/// async fn invalid(database: &Database) {
///     let users = Table::new("users");
///     let id = users.column::<i32>("id");
///     let _ = Elephant::new()
///         .delete_from(users)
///         .where_(id.eq(1))
///         .all(database)
///         .await;
/// }
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NoReturning;

mod sealed {
    pub trait IntoSelectItem {
        fn into_select_item(self) -> crate::ast::SelectItem;
    }

    pub trait IntoProjection {
        fn into_projection(self) -> crate::ast::Projection;
    }
}

/// One item of a SELECT projection: a column, an expression or an aliased expression.
pub trait IntoSelectItem: sealed::IntoSelectItem {
    /// The Rust type of the value this item produces.
    type Output;
}

impl<E: IntoExpression> sealed::IntoSelectItem for E {
    fn into_select_item(self) -> SelectItem {
        SelectItem {
            expression: self.into_expression(),
            alias: None,
        }
    }
}

impl<E: IntoExpression> IntoSelectItem for E {
    type Output = E::SqlType;
}

impl<T> sealed::IntoSelectItem for Aliased<T> {
    fn into_select_item(self) -> SelectItem {
        self.item
    }
}

impl<T> IntoSelectItem for Aliased<T> {
    type Output = T;
}

/// A SELECT projection: a single item or a tuple of items.
///
/// `Output` is the Rust shape of one projected row, such as `(i32, String)`.
pub trait IntoProjection: sealed::IntoProjection {
    type Output;
}

impl<S: IntoSelectItem> sealed::IntoProjection for S {
    fn into_projection(self) -> ast::Projection {
        ast::Projection::Items(vec![self.into_select_item()])
    }
}

impl<S: IntoSelectItem> IntoProjection for S {
    type Output = S::Output;
}

macro_rules! tuple_projection {
    ($($item:ident),+) => {
        impl<$($item: IntoSelectItem),+> sealed::IntoProjection for ($($item,)+) {
            #[allow(non_snake_case)]
            fn into_projection(self) -> ast::Projection {
                let ($($item,)+) = self;
                ast::Projection::Items(vec![
                    $(sealed::IntoSelectItem::into_select_item($item)),+
                ])
            }
        }

        impl<$($item: IntoSelectItem),+> IntoProjection for ($($item,)+) {
            type Output = ($($item::Output,)+);
        }
    };
}

tuple_projection!(A, B);
tuple_projection!(A, B, C);
tuple_projection!(A, B, C, D);
tuple_projection!(A, B, C, D, E);
tuple_projection!(A, B, C, D, E, F);
tuple_projection!(A, B, C, D, E, F, G);
tuple_projection!(A, B, C, D, E, F, G, H);
tuple_projection!(A, B, C, D, E, F, G, H, I);
tuple_projection!(A, B, C, D, E, F, G, H, I, J);
tuple_projection!(A, B, C, D, E, F, G, H, I, J, K);
tuple_projection!(A, B, C, D, E, F, G, H, I, J, K, L);

pub(crate) fn projection_of<P: IntoProjection>(projection: P) -> ast::Projection {
    sealed::IntoProjection::into_projection(projection)
}
