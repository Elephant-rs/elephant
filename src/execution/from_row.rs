use crate::decode::{Decode, DecodeError, Row};
use crate::query::AllColumns;

/// Conversion of one result row into a Rust value.
///
/// Implemented by Elephant for [`Row`], for every decodable type (a
/// one-column row) and for tuples of decodable types (decoded by position).
/// Implement it for your own structs to map rows by column name:
///
/// ```
/// use elephant::{DecodeError, FromRow, Row};
///
/// struct User {
///     id: i32,
///     email: Option<String>,
/// }
///
/// impl FromRow for User {
///     fn from_row(row: Row) -> Result<Self, DecodeError> {
///         Ok(Self {
///             id: row.get("id")?,
///             email: row.get("email")?,
///         })
///     }
/// }
/// ```
pub trait FromRow: Sized {
    fn from_row(row: Row) -> Result<Self, DecodeError>;
}

impl FromRow for Row {
    fn from_row(row: Row) -> Result<Self, DecodeError> {
        Ok(row)
    }
}

impl<T: Decode> FromRow for T {
    fn from_row(row: Row) -> Result<Self, DecodeError> {
        expect_columns(&row, 1)?;
        row.get(0)
    }
}

fn expect_columns(row: &Row, expected: usize) -> Result<(), DecodeError> {
    if row.len() == expected {
        Ok(())
    } else {
        Err(DecodeError::ColumnCount {
            expected,
            actual: row.len(),
        })
    }
}

macro_rules! tuple_from_row {
    ($count:literal => $($item:ident $index:tt),+) => {
        impl<$($item: Decode),+> FromRow for ($($item,)+) {
            fn from_row(row: Row) -> Result<Self, DecodeError> {
                expect_columns(&row, $count)?;
                Ok(($(row.get::<$item, usize>($index)?,)+))
            }
        }
    };
}

tuple_from_row!(2 => A 0, B 1);
tuple_from_row!(3 => A 0, B 1, C 2);
tuple_from_row!(4 => A 0, B 1, C 2, D 3);
tuple_from_row!(5 => A 0, B 1, C 2, D 3, E 4);
tuple_from_row!(6 => A 0, B 1, C 2, D 3, E 4, F 5);
tuple_from_row!(7 => A 0, B 1, C 2, D 3, E 4, F 5, G 6);
tuple_from_row!(8 => A 0, B 1, C 2, D 3, E 4, F 5, G 6, H 7);
tuple_from_row!(9 => A 0, B 1, C 2, D 3, E 4, F 5, G 6, H 7, I 8);
tuple_from_row!(10 => A 0, B 1, C 2, D 3, E 4, F 5, G 6, H 7, I 8, J 9);
tuple_from_row!(11 => A 0, B 1, C 2, D 3, E 4, F 5, G 6, H 7, I 8, J 9, K 10);
tuple_from_row!(12 => A 0, B 1, C 2, D 3, E 4, F 5, G 6, H 7, I 8, J 9, K 10, L 11);

mod sealed {
    pub trait Projected {}

    /// `Self` decodes a projection item of type `T`: `T` itself, or
    /// `Option<T>` when the item may be NULL.
    #[diagnostic::on_unimplemented(
        message = "rows of a projection of `{T}` cannot be decoded as `{Self}`",
        note = "use the projection's own types, wrapping any item that may be NULL in `Option`"
    )]
    pub trait NullableItem<T> {}
}

/// The row type a projection produces: its own Rust shape, or [`Row`] for
/// `SELECT *`.
#[diagnostic::on_unimplemented(
    message = "`{Self}` rows cannot be fetched",
    note = "a mutation without `returning(...)` produces no rows: run it with `execute`"
)]
pub trait Projected: sealed::Projected {
    type Row: FromRow;
}

impl sealed::Projected for AllColumns {}

impl Projected for AllColumns {
    type Row = Row;
}

impl<T: FromRow> sealed::Projected for T {}

impl<T: FromRow> Projected for T {
    type Row = T;
}

impl<T: Decode> sealed::NullableItem<T> for T {}

impl<T: Decode> sealed::NullableItem<T> for Option<T> {}

/// `Self` can be decoded from the rows of a projection whose Rust shape is
/// `O`.
///
/// For a typed projection, `Self` is `O` where any item may be wrapped in
/// `Option`. Aggregates over no rows and columns from the optional side of
/// an outer join are NULL; request `Option<T>` for them, as decoding NULL
/// into a plain `T` fails with [`DecodeError::UnexpectedNull`]. Changing an
/// item's type does not compile:
///
/// ```compile_fail
/// use elephant::{Database, Elephant, Table};
/// async fn invalid(database: &Database) {
///     let users = Table::new("users");
///     let id = users.column::<i32>("id");
///     let _ = Elephant::new()
///         .select(&id)
///         .from(users)
///         .all_as::<String, _>(database)
///         .await;
/// }
/// ```
///
/// For `SELECT *`, whose columns are only known at run time, `Self` is any
/// [`FromRow`] type.
#[diagnostic::on_unimplemented(
    message = "rows of a projection of `{O}` cannot be decoded as `{Self}`",
    note = "use the projection's own types, wrapping any item that may be NULL in `Option`"
)]
pub trait FromProjection<O>: FromRow {}

impl<T, R> FromProjection<T> for R
where
    R: sealed::NullableItem<T> + Decode,
    T: Decode,
{
}

impl<R: FromRow> FromProjection<AllColumns> for R {}

macro_rules! tuple_from_projection {
    ($($item:ident $row:ident),+) => {
        impl<$($item, $row: sealed::NullableItem<$item>),+> FromProjection<($($item,)+)>
            for ($($row,)+)
        where
            ($($row,)+): FromRow,
        {
        }
    };
}

tuple_from_projection!(A RA, B RB);
tuple_from_projection!(A RA, B RB, C RC);
tuple_from_projection!(A RA, B RB, C RC, D RD);
tuple_from_projection!(A RA, B RB, C RC, D RD, E RE);
tuple_from_projection!(A RA, B RB, C RC, D RD, E RE, F RF);
tuple_from_projection!(A RA, B RB, C RC, D RD, E RE, F RF, G RG);
tuple_from_projection!(A RA, B RB, C RC, D RD, E RE, F RF, G RG, H RH);
tuple_from_projection!(A RA, B RB, C RC, D RD, E RE, F RF, G RG, H RH, I RI);
tuple_from_projection!(A RA, B RB, C RC, D RD, E RE, F RF, G RG, H RH, I RI, J RJ);
tuple_from_projection!(A RA, B RB, C RC, D RD, E RE, F RF, G RG, H RH, I RI, J RJ, K RK);
tuple_from_projection!(A RA, B RB, C RC, D RD, E RE, F RF, G RG, H RH, I RI, J RJ, K RK, L RL);

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use crate::decode::RowColumn;

    use super::*;

    const INT4: u32 = 23;
    const TEXT: u32 = 25;

    fn row(columns: &[(&str, u32, Option<&str>)]) -> Row {
        Row::new(
            Arc::from(
                columns
                    .iter()
                    .map(|(name, type_oid, _)| RowColumn {
                        name: (*name).to_owned(),
                        type_oid: *type_oid,
                        binary: false,
                    })
                    .collect::<Vec<_>>(),
            ),
            columns
                .iter()
                .map(|(_, _, value)| value.map(|text| text.as_bytes().to_vec()))
                .collect(),
        )
    }

    #[test]
    fn tuples_decode_by_position() {
        let row = row(&[("id", INT4, Some("7")), ("name", TEXT, Some("Ana"))]);
        assert_eq!(<(i32, String)>::from_row(row), Ok((7, "Ana".to_owned())));
    }

    #[test]
    fn single_values_decode_from_one_column_rows() {
        assert_eq!(i32::from_row(row(&[("count", INT4, Some("3"))])), Ok(3));
        assert_eq!(
            Option::<i32>::from_row(row(&[("sum", INT4, None)])),
            Ok(None)
        );
    }

    #[test]
    fn a_column_count_mismatch_is_reported() {
        let three = row(&[
            ("a", INT4, Some("1")),
            ("b", INT4, Some("2")),
            ("c", INT4, Some("3")),
        ]);
        assert_eq!(
            <(i32, i32)>::from_row(three.clone()),
            Err(DecodeError::ColumnCount {
                expected: 2,
                actual: 3
            })
        );
        assert_eq!(
            i32::from_row(three),
            Err(DecodeError::ColumnCount {
                expected: 1,
                actual: 3
            })
        );
    }

    #[test]
    fn null_into_a_plain_type_names_the_column() {
        assert_eq!(
            <(i32, String)>::from_row(row(&[("id", INT4, Some("1")), ("name", TEXT, None)])),
            Err(DecodeError::UnexpectedNull {
                column: "name".to_owned(),
                rust_type: "String"
            })
        );
    }

    #[test]
    fn rows_map_to_themselves() {
        let original = row(&[("id", INT4, Some("1"))]);
        let mapped = Row::from_row(original);
        assert_eq!(mapped.map(|row| row.len()), Ok(1));
    }
}
