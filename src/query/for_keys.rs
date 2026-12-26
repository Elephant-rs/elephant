//! `for_keys`: one SELECT for the rows of many keys of a column, such as
//! the posts of every user on a page, instead of one query per user.

use std::collections::HashSet;
use std::hash::Hash;
use std::marker::PhantomData;

use crate::ast::{self, Logical, Projection, SelectItem};
use crate::postgres::{CompileError, CompiledQuery};
use crate::schema::Column;
use crate::types::ArrayElement;

use super::SelectQuery;

/// A SELECT that runs once for many keys of a column, built by
/// [`SelectQuery::for_keys`]. Run it with `all` or `all_as` to get its
/// rows grouped by key in a [`RowsByKey`](crate::RowsByKey).
#[must_use = "a query does nothing until it is run"]
pub struct ForKeys<O, K> {
    pub(crate) query: SelectQuery<O>,
    set_operation: bool,
    key: PhantomData<fn() -> K>,
}

impl<O, K> Clone for ForKeys<O, K> {
    fn clone(&self) -> Self {
        Self {
            query: self.query.clone(),
            set_operation: self.set_operation,
            key: PhantomData,
        }
    }
}

impl<O, K> std::fmt::Debug for ForKeys<O, K> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_tuple("ForKeys").field(&self.query).finish()
    }
}

impl<O> SelectQuery<O> {
    /// Runs this query once for every key in `keys`, to load the related
    /// rows of many parents in one round trip (no N+1 queries).
    ///
    /// The query gets `column = ANY ($n)`, with the distinct keys as one
    /// array parameter (added to any `where_` with `AND`), and `column` is
    /// selected first so each row can be grouped by its key:
    ///
    /// ```
    /// use elephant::{Elephant, Table};
    ///
    /// #[derive(Table)]
    /// #[table(name = "posts")]
    /// pub struct Post {
    ///     #[column(primary_key)]
    ///     pub id: i64,
    ///     pub user_id: i64,
    ///     pub title: String,
    /// }
    ///
    /// let posts = Elephant::new()
    ///     .select_all()
    ///     .from(Post::table())
    ///     .order_by(Post::id.asc())
    ///     .for_keys(&Post::user_id, [1_i64, 2, 1]);
    /// let compiled = posts.to_sql().unwrap();
    /// assert_eq!(
    ///     compiled.sql,
    ///     r#"SELECT "posts"."user_id", * FROM "posts" WHERE "posts"."user_id" = ANY ($1) ORDER BY "posts"."id" ASC"#
    /// );
    /// ```
    ///
    /// `ORDER BY` orders the rows within each key. `LIMIT` and `OFFSET`
    /// apply to the whole result, not per key.
    ///
    /// The keys have the column's type: `i64` keys for a `UserId` column
    /// do not compile.
    ///
    /// ```compile_fail
    /// # use elephant::{Elephant, PgNewtype, Table};
    /// # #[derive(Clone, Copy, PartialEq, Eq, Hash, PgNewtype)]
    /// # pub struct UserId(i64);
    /// # #[derive(Table)]
    /// # #[table(name = "posts")]
    /// # pub struct Post { pub id: i64, pub user_id: UserId }
    /// let _ = Elephant::new()
    ///     .select_all()
    ///     .from(Post::table())
    ///     .for_keys(&Post::user_id, [1_i64, 2]);
    /// ```
    pub fn for_keys<K>(self, column: &Column<K>, keys: impl IntoIterator<Item = K>) -> ForKeys<O, K>
    where
        K: ArrayElement + Eq + Hash,
    {
        let mut query = self;
        let matches_keys = column.eq_any(distinct(keys)).node;
        query.ast.selection = Some(match query.ast.selection.take() {
            None => matches_keys,
            Some(selection) => ast::Expression::Logical {
                operator: Logical::And,
                left: Box::new(selection),
                right: Box::new(matches_keys),
            },
        });

        let key = SelectItem {
            expression: column.node(),
            alias: None,
        };
        query.ast.projection = match std::mem::replace(&mut query.ast.projection, Projection::All) {
            Projection::All => Projection::ItemsAndAll(vec![key]),
            Projection::Items(mut items) => {
                items.insert(0, key);
                Projection::Items(items)
            }
            Projection::ItemsAndAll(mut items) => {
                items.insert(0, key);
                Projection::ItemsAndAll(items)
            }
        };

        ForKeys {
            set_operation: !query.ast.compound.is_empty(),
            query,
            key: PhantomData,
        }
    }
}

impl<O, K> ForKeys<O, K> {
    /// Compiles the query, for inspection or logging.
    pub fn to_sql(&self) -> Result<CompiledQuery, CompileError> {
        if self.set_operation {
            return Err(CompileError::KeysWithSetOperation);
        }
        self.query.to_sql()
    }
}

/// The keys in their first order, each once, so the array parameter is
/// deterministic and as small as possible.
fn distinct<K: Eq + Hash>(keys: impl IntoIterator<Item = K>) -> Vec<K> {
    let keys: Vec<K> = keys.into_iter().collect();
    let first: Vec<bool> = {
        let mut seen = HashSet::with_capacity(keys.len());
        keys.iter().map(|key| seen.insert(key)).collect()
    };
    keys.into_iter()
        .zip(first)
        .filter_map(|(key, first)| first.then_some(key))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::distinct;

    #[test]
    fn distinct_keeps_the_first_occurrence_in_order() {
        assert_eq!(distinct([3, 1, 3, 2, 1]), vec![3, 1, 2]);
        assert_eq!(distinct(Vec::<i32>::new()), Vec::<i32>::new());
    }
}
