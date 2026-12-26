//! Running a [`ForKeys`] query: one round trip, rows grouped by key.

use std::collections::HashMap;
use std::fmt;
use std::hash::Hash;

use crate::decode::{Decode, Row};
use crate::error::Error;
use crate::observability;
use crate::query::ForKeys;

use super::{Executor, FromProjection, FromRow, Projected};

/// The rows of a [`ForKeys`] query, grouped by key.
///
/// Each group keeps the order of the query's `ORDER BY`. A key without
/// rows has an empty group.
pub struct RowsByKey<K, R> {
    groups: HashMap<K, Vec<R>>,
}

impl<K: Eq + Hash, R> RowsByKey<K, R> {
    /// The rows of `key`, empty when it has none.
    pub fn of(&self, key: &K) -> &[R] {
        self.groups.get(key).map_or(&[], Vec::as_slice)
    }

    /// Takes the rows of `key` out, leaving it empty. Use it to move the
    /// rows into the parent without cloning them.
    pub fn take(&mut self, key: &K) -> Vec<R> {
        self.groups.remove(key).unwrap_or_default()
    }

    /// Every key that has rows, with its rows.
    pub fn into_map(self) -> HashMap<K, Vec<R>> {
        self.groups
    }
}

impl<K: fmt::Debug, R: fmt::Debug> fmt::Debug for RowsByKey<K, R> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_map().entries(&self.groups).finish()
    }
}

impl<O, K: Decode + Eq + Hash> ForKeys<O, K> {
    /// Runs the query and groups its rows, decoded into the projection's
    /// type, by key.
    pub async fn all(&self, executor: impl Executor) -> Result<RowsByKey<K, O::Row>, Error>
    where
        O: Projected,
    {
        group(executor.fetch(&self.to_sql()?).await?)
    }

    /// Like `all`, decoding into `R`: a struct that derives `Table` for
    /// `select_all`, or the projection's type with items made `Option`.
    pub async fn all_as<R: FromProjection<O>>(
        &self,
        executor: impl Executor,
    ) -> Result<RowsByKey<K, R>, Error> {
        group(executor.fetch(&self.to_sql()?).await?)
    }
}

/// Splits the key, selected first, off each row and decodes the rest.
fn group<K: Decode + Eq + Hash, R: FromRow>(rows: Vec<Row>) -> Result<RowsByKey<K, R>, Error> {
    let Some(first) = rows.first() else {
        return Ok(RowsByKey {
            groups: HashMap::new(),
        });
    };
    let rest = first.columns_after_first();
    observability::decode(rows.len(), || {
        let mut groups: HashMap<K, Vec<R>> = HashMap::new();
        for row in rows {
            let (key, row) = row.split_first::<K>(&rest)?;
            groups.entry(key).or_default().push(R::from_row(row)?);
        }
        Ok(RowsByKey { groups })
    })
}
