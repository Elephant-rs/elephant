//! The execution operations of queries: `all`, `one`, `optional` and
//! `execute`. Each compiles the query, runs the `CompiledQuery` on an
//! executor and maps the rows.

use crate::decode::Row;
use crate::error::Error;
use crate::observability;
use crate::postgres::CompiledQuery;
use crate::query::{DeleteQuery, InsertQuery, RawQuery, SelectQuery, UpdateQuery};

use super::stream::{RowStream, stream};
use super::{Executor, ExpectedRows, FromProjection, FromRow, Projected, RowCountError};

async fn all<R: FromRow, E: Executor>(query: &CompiledQuery, executor: E) -> Result<Vec<R>, Error> {
    let rows = executor.fetch(query).await?;
    observability::decode(rows.len(), || {
        rows.into_iter()
            .map(|row| R::from_row(row).map_err(Error::from))
            .collect()
    })
}

async fn optional<R: FromRow, E: Executor>(
    query: &CompiledQuery,
    executor: E,
    expected: ExpectedRows,
) -> Result<Option<R>, Error> {
    let mut rows = executor.fetch(query).await?;
    match rows.len() {
        0 if expected == ExpectedRows::AtMostOne => Ok(None),
        1 => match rows.pop() {
            Some(row) => Ok(Some(observability::decode(1, || R::from_row(row))?)),
            None => Ok(None),
        },
        count => Err(RowCountError::new(expected, count).into()),
    }
}

async fn one<R: FromRow, E: Executor>(query: &CompiledQuery, executor: E) -> Result<R, Error> {
    match optional(query, executor, ExpectedRows::ExactlyOne).await? {
        Some(row) => Ok(row),
        None => Err(RowCountError::new(ExpectedRows::ExactlyOne, 0).into()),
    }
}

/// `all`, `one`, `optional` and their `_as` forms for statements that
/// produce typed rows: SELECT, and mutations with `RETURNING`.
macro_rules! typed_rows {
    ($($query:ident),+ $(,)?) => {
        $(
            impl<O> $query<O> {
                /// Runs the statement and decodes every row into the
                /// projection's type.
                pub async fn all<E: Executor>(&self, executor: E) -> Result<Vec<O::Row>, Error>
                where
                    O: Projected,
                {
                    all(&self.to_sql()?, executor).await
                }

                /// Runs the statement and decodes exactly one row. Zero or
                /// several rows fail with [`RowCountError`].
                pub async fn one<E: Executor>(&self, executor: E) -> Result<O::Row, Error>
                where
                    O: Projected,
                {
                    one(&self.to_sql()?, executor).await
                }

                /// Runs the statement and decodes zero or one row. Several
                /// rows fail with [`RowCountError`].
                pub async fn optional<E: Executor>(
                    &self,
                    executor: E,
                ) -> Result<Option<O::Row>, Error>
                where
                    O: Projected,
                {
                    optional(&self.to_sql()?, executor, ExpectedRows::AtMostOne).await
                }

                /// Like `all`, decoding into `R`: the projection's type with
                /// any item made `Option`, or any [`FromRow`] type for `*`.
                /// See [`FromProjection`].
                pub async fn all_as<R: FromProjection<O>, E: Executor>(
                    &self,
                    executor: E,
                ) -> Result<Vec<R>, Error> {
                    all(&self.to_sql()?, executor).await
                }

                pub async fn one_as<R: FromProjection<O>, E: Executor>(
                    &self,
                    executor: E,
                ) -> Result<R, Error> {
                    one(&self.to_sql()?, executor).await
                }

                pub async fn optional_as<R: FromProjection<O>, E: Executor>(
                    &self,
                    executor: E,
                ) -> Result<Option<R>, Error> {
                    optional(&self.to_sql()?, executor, ExpectedRows::AtMostOne).await
                }

                /// Runs the statement and returns its rows as a
                /// [`RowStream`], read and decoded one at a time instead
                /// of collected into a `Vec`.
                pub async fn stream<'e>(
                    &self,
                    executor: impl Executor + 'e,
                ) -> Result<RowStream<'e, O::Row>, Error>
                where
                    O: Projected,
                {
                    stream(&self.to_sql()?, executor).await
                }

                /// Like `stream`, decoding into `R`. See [`FromProjection`].
                pub async fn stream_as<'e, R: FromProjection<O>>(
                    &self,
                    executor: impl Executor + 'e,
                ) -> Result<RowStream<'e, R>, Error> {
                    stream(&self.to_sql()?, executor).await
                }
            }
        )+
    };
}

typed_rows!(SelectQuery, InsertQuery, UpdateQuery, DeleteQuery);

/// `execute` for mutations, with or without `RETURNING`.
macro_rules! affected_rows {
    ($($query:ident),+ $(,)?) => {
        $(
            impl<R> $query<R> {
                /// Runs the statement and returns the number of rows it
                /// inserted, updated or deleted.
                pub async fn execute<E: Executor>(&self, executor: E) -> Result<u64, Error> {
                    executor.execute(&self.to_sql()?).await
                }
            }
        )+
    };
}

affected_rows!(InsertQuery, UpdateQuery, DeleteQuery);

impl RawQuery {
    /// Runs the statement and returns every row.
    pub async fn all<E: Executor>(&self, executor: E) -> Result<Vec<Row>, Error> {
        all(&self.to_sql(), executor).await
    }

    pub async fn one<E: Executor>(&self, executor: E) -> Result<Row, Error> {
        one(&self.to_sql(), executor).await
    }

    pub async fn optional<E: Executor>(&self, executor: E) -> Result<Option<Row>, Error> {
        optional(&self.to_sql(), executor, ExpectedRows::AtMostOne).await
    }

    /// Runs the statement and decodes every row into `R`.
    pub async fn all_as<R: FromRow, E: Executor>(&self, executor: E) -> Result<Vec<R>, Error> {
        all(&self.to_sql(), executor).await
    }

    pub async fn one_as<R: FromRow, E: Executor>(&self, executor: E) -> Result<R, Error> {
        one(&self.to_sql(), executor).await
    }

    pub async fn optional_as<R: FromRow, E: Executor>(
        &self,
        executor: E,
    ) -> Result<Option<R>, Error> {
        optional(&self.to_sql(), executor, ExpectedRows::AtMostOne).await
    }

    /// Runs the statement and returns its rows as a [`RowStream`], read
    /// one at a time.
    pub async fn stream<'e>(
        &self,
        executor: impl Executor + 'e,
    ) -> Result<RowStream<'e, Row>, Error> {
        stream(&self.to_sql(), executor).await
    }

    /// Like `stream`, decoding every row into `R`.
    pub async fn stream_as<'e, R: FromRow>(
        &self,
        executor: impl Executor + 'e,
    ) -> Result<RowStream<'e, R>, Error> {
        stream(&self.to_sql(), executor).await
    }

    /// Runs the statement and returns the number of rows it affected.
    pub async fn execute<E: Executor>(&self, executor: E) -> Result<u64, Error> {
        executor.execute(&self.to_sql()).await
    }
}
