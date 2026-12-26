use std::fmt;
use std::sync::Arc;

use super::Decode;
use super::DecodeError;
use super::value::{Failure, sealed};

/// The name and PostgreSQL type of one result column.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RowColumn {
    pub(crate) name: String,
    pub(crate) type_oid: u32,
    /// Whether the server sends this column's values in binary format.
    pub(crate) binary: bool,
}

/// One row of a query result.
///
/// Column descriptions are shared by all rows of the same result.
#[derive(Clone)]
pub struct Row {
    columns: Arc<[RowColumn]>,
    values: Vec<Option<Vec<u8>>>,
}

impl Row {
    pub(crate) fn new(columns: Arc<[RowColumn]>, values: Vec<Option<Vec<u8>>>) -> Self {
        Self { columns, values }
    }

    pub fn len(&self) -> usize {
        self.values.len()
    }

    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    /// The column names, in result order.
    pub fn column_names(&self) -> impl Iterator<Item = &str> {
        self.columns.iter().map(|column| column.name.as_str())
    }

    /// Every value as text, for results requested in text format. The
    /// server sends text in the session's `client_encoding`, which Elephant
    /// sets to UTF-8.
    pub(crate) fn text_values(self) -> Result<Vec<Option<String>>, DecodeError> {
        self.values
            .into_iter()
            .zip(self.columns.iter())
            .map(|(value, column)| {
                value
                    .map(|bytes| {
                        String::from_utf8(bytes).map_err(|_| DecodeError::InvalidValue {
                            column: column.name.clone(),
                            rust_type: "String",
                        })
                    })
                    .transpose()
            })
            .collect()
    }

    /// The descriptions of every column but the first, shared by the rows
    /// [`split_first`](Self::split_first) returns.
    pub(crate) fn columns_after_first(&self) -> Arc<[RowColumn]> {
        self.columns.iter().skip(1).cloned().collect()
    }

    /// Decodes the first column and returns it with the row of the other
    /// columns, described by `rest` (from `columns_after_first`).
    pub(crate) fn split_first<K: Decode>(
        mut self,
        rest: &Arc<[RowColumn]>,
    ) -> Result<(K, Row), DecodeError> {
        let first = self.get::<K, usize>(0)?;
        self.values.remove(0);
        Ok((first, Row::new(Arc::clone(rest), self.values)))
    }

    /// Decodes the value of a column, selected by position or by name.
    pub fn get<T: Decode, I: RowIndex>(&self, index: I) -> Result<T, DecodeError> {
        let position = sealed_index::RowIndex::position(&index, self)?;
        let column = &self.columns[position];
        let value = self.values[position].as_deref();
        <T as sealed::Decode>::decode(column.type_oid, column.binary, value).map_err(|failure| {
            let column = column.name.clone();
            let rust_type = <T as sealed::Decode>::RUST_TYPE;
            match failure {
                Failure::UnexpectedNull => DecodeError::UnexpectedNull { column, rust_type },
                Failure::TypeMismatch => DecodeError::TypeMismatch {
                    column,
                    rust_type,
                    type_oid: self.columns[position].type_oid,
                },
                Failure::InvalidValue => DecodeError::InvalidValue { column, rust_type },
            }
        })
    }
}

/// Result values are not shown, only the shape of the row.
impl fmt::Debug for Row {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Row")
            .field("columns", &self.columns)
            .finish_non_exhaustive()
    }
}

mod sealed_index {
    pub trait RowIndex {
        fn position(&self, row: &super::Row) -> Result<usize, super::DecodeError>;
    }
}

/// A column position (`usize`) or a column name (`&str`).
///
/// With duplicate column names, a name selects the first matching column.
pub trait RowIndex: sealed_index::RowIndex {}

impl sealed_index::RowIndex for usize {
    fn position(&self, row: &Row) -> Result<usize, DecodeError> {
        if *self < row.values.len() {
            Ok(*self)
        } else {
            Err(DecodeError::ColumnIndexOutOfRange {
                index: *self,
                columns: row.values.len(),
            })
        }
    }
}

impl RowIndex for usize {}

impl sealed_index::RowIndex for &str {
    fn position(&self, row: &Row) -> Result<usize, DecodeError> {
        row.columns
            .iter()
            .position(|column| column.name == *self)
            .ok_or_else(|| DecodeError::ColumnNotFound {
                name: (*self).to_owned(),
            })
    }
}

impl RowIndex for &str {}

#[cfg(test)]
mod tests {
    use super::*;

    fn row() -> Row {
        Row::new(
            Arc::from(vec![
                RowColumn {
                    name: "id".to_owned(),
                    type_oid: 23,
                    binary: false,
                },
                RowColumn {
                    name: "email".to_owned(),
                    type_oid: 25,
                    binary: false,
                },
            ]),
            vec![Some(b"7".to_vec()), None],
        )
    }

    #[test]
    fn values_by_position_and_name() {
        let row = row();
        assert_eq!(row.get::<i32, _>(0), Ok(7));
        assert_eq!(row.get::<i32, _>("id"), Ok(7));
        assert_eq!(row.get::<Option<String>, _>("email"), Ok(None));
        assert_eq!(row.column_names().collect::<Vec<_>>(), ["id", "email"]);
        assert_eq!(row.len(), 2);
    }

    #[test]
    fn errors_name_the_column_and_types() {
        let row = row();
        assert_eq!(
            row.get::<String, _>("email"),
            Err(DecodeError::UnexpectedNull {
                column: "email".to_owned(),
                rust_type: "String"
            })
        );
        assert_eq!(
            row.get::<i64, _>(0),
            Err(DecodeError::TypeMismatch {
                column: "id".to_owned(),
                rust_type: "i64",
                type_oid: 23
            })
        );
        assert_eq!(
            row.get::<i32, _>(2),
            Err(DecodeError::ColumnIndexOutOfRange {
                index: 2,
                columns: 2
            })
        );
        assert_eq!(
            row.get::<i32, _>("missing"),
            Err(DecodeError::ColumnNotFound {
                name: "missing".to_owned()
            })
        );
    }

    #[test]
    fn debug_hides_values() {
        let debug = format!("{:?}", row());
        assert!(debug.contains("email"));
        assert!(!debug.contains("Some"));
    }
}
