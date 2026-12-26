//! The typed columns of a CTE or derived table, named after its projection.

use crate::ast::{Expression, Projection};
use crate::schema::{Column, Identifier, Table};

mod sealed {
    pub trait Sealed {}
}

/// A tuple projection whose items can be referenced as typed columns of a
/// CTE or derived table: `(A, B)` gives `(Column<A>, Column<B>)`.
///
/// A single-item projection is referenced with `column()` instead.
pub trait RowColumns: sealed::Sealed {
    type Columns;

    #[doc(hidden)]
    fn columns(table: &Table, names: &[Identifier]) -> Self::Columns;
}

macro_rules! tuple_row_columns {
    ($($item:ident $index:tt),+) => {
        impl<$($item),+> sealed::Sealed for ($($item,)+) {}

        impl<$($item),+> RowColumns for ($($item,)+) {
            type Columns = ($(Column<$item>,)+);

            fn columns(table: &Table, names: &[Identifier]) -> Self::Columns {
                ($(Column::new(table.clone(), name(names, $index)),)+)
            }
        }
    };
}

tuple_row_columns!(A 0, B 1);
tuple_row_columns!(A 0, B 1, C 2);
tuple_row_columns!(A 0, B 1, C 2, D 3);
tuple_row_columns!(A 0, B 1, C 2, D 3, E 4);
tuple_row_columns!(A 0, B 1, C 2, D 3, E 4, F 5);
tuple_row_columns!(A 0, B 1, C 2, D 3, E 4, F 5, G 6);
tuple_row_columns!(A 0, B 1, C 2, D 3, E 4, F 5, G 6, H 7);

/// The name of the column at `index`. The names come from the projection
/// that also fixes the tuple's arity, so the fallback is never reached.
fn name(names: &[Identifier], index: usize) -> String {
    names.get(index).map_or_else(
        || format!("column{}", index + 1),
        |name| name.as_str().to_owned(),
    )
}

/// The column names a projection gives a CTE or derived table: each item's
/// alias, else its column name, else `column{n}` counting from 1. Elephant
/// lists them explicitly, so they never depend on PostgreSQL's naming of
/// unaliased expressions. `*` gives no list.
pub(crate) fn projection_names(projection: &Projection) -> Vec<Identifier> {
    match projection {
        Projection::All | Projection::ItemsAndAll(_) => Vec::new(),
        Projection::Items(items) => items
            .iter()
            .enumerate()
            .map(|(index, item)| match (&item.alias, &item.expression) {
                (Some(alias), _) => alias.clone(),
                (None, Expression::Column(column)) => column.name.clone(),
                (None, _) => Identifier::new(format!("column{}", index + 1)),
            })
            .collect(),
    }
}
