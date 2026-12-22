use std::fmt;
use std::marker::PhantomData;

use crate::ast::{CommonTableExpression, CteQuery};
use crate::decode::Decode;
use crate::schema::{Column, Identifier, Table};

use super::row_columns::projection_names;
use super::{DeleteQuery, InsertQuery, RowColumns, SelectQuery, UpdateQuery};

/// A common table expression: `name (columns) AS (query)` in a `WITH`
/// clause, attached to a query with `SelectQuery::with`.
///
/// Its columns are typed after the query's projection and named after it
/// (each item's alias, else its column name, else `column{n}`):
///
/// ```
/// use elephant::{Cte, Elephant, Table};
/// let db = Elephant::new();
/// let users = Table::new("users");
/// let id = users.column::<i32>("id");
/// let name = users.column::<String>("name");
///
/// let adults = Cte::new("adults", db.select((&id, &name)).from(users));
/// let (adult_id, adult_name) = adults.columns();
/// let query = db
///     .select(&adult_name)
///     .with(&adults)
///     .from(&adults)
///     .where_(adult_id.gt(10));
/// assert_eq!(
///     query.to_sql().unwrap().sql,
///     "WITH \"adults\" (\"id\", \"name\") AS (SELECT \"users\".\"id\", \"users\".\"name\" \
///      FROM \"users\") SELECT \"adults\".\"name\" FROM \"adults\" WHERE \"adults\".\"id\" > $1"
/// );
/// ```
pub struct Cte<O> {
    pub(crate) definition: CommonTableExpression,
    marker: PhantomData<fn() -> O>,
}

mod sealed {
    pub trait IntoCteQuery {
        fn into_cte_query(self) -> (crate::ast::CteQuery, Vec<crate::schema::Identifier>);
    }
}

/// A statement a CTE can name: a SELECT, or an INSERT, UPDATE or DELETE
/// (whose `RETURNING` rows the CTE yields).
pub trait IntoCteQuery: sealed::IntoCteQuery {
    type Output;
}

impl<O> sealed::IntoCteQuery for SelectQuery<O> {
    fn into_cte_query(self) -> (CteQuery, Vec<Identifier>) {
        let names = projection_names(&self.ast.projection);
        (CteQuery::Select(Box::new(self.ast)), names)
    }
}

impl<O> IntoCteQuery for SelectQuery<O> {
    type Output = O;
}

macro_rules! mutation_cte {
    ($($query:ident => $variant:ident),+ $(,)?) => {
        $(
            impl<R> sealed::IntoCteQuery for $query<R> {
                fn into_cte_query(self) -> (CteQuery, Vec<Identifier>) {
                    let names = self
                        .ast
                        .returning
                        .as_ref()
                        .map(projection_names)
                        .unwrap_or_default();
                    (CteQuery::$variant(Box::new(self.ast)), names)
                }
            }

            impl<R> IntoCteQuery for $query<R> {
                type Output = R;
            }
        )+
    };
}

mutation_cte!(InsertQuery => Insert, UpdateQuery => Update, DeleteQuery => Delete);

impl<O> Cte<O> {
    pub fn new<Q: IntoCteQuery<Output = O>>(name: impl Into<String>, query: Q) -> Self {
        let (query, columns) = query.into_cte_query();
        Self::from_definition(CommonTableExpression {
            name: Identifier::new(name),
            columns,
            query,
        })
    }

    /// `WITH RECURSIVE name AS (base UNION ALL step)`. `step` receives the
    /// CTE itself to reference its columns, as a hierarchy walk does:
    ///
    /// ```
    /// use elephant::{Cte, Elephant, Table};
    /// let db = Elephant::new();
    /// let categories = Table::new("categories");
    /// let id = categories.column::<i32>("id");
    /// let parent = categories.column::<Option<i32>>("parent_id");
    ///
    /// let tree = Cte::recursive(
    ///     "tree",
    ///     db.select((&id, &parent)).from(categories.clone()).where_(parent.is_null()),
    ///     |tree| {
    ///         let (tree_id, _) = tree.columns();
    ///         db.select((&id, &parent))
    ///             .from(categories.clone())
    ///             .inner_join(tree, parent.eq(&tree_id))
    ///     },
    /// );
    /// let sql = db.select(tree.columns().0).with(&tree).from(&tree).to_sql().unwrap().sql;
    /// assert!(sql.starts_with("WITH RECURSIVE \"tree\" (\"id\", \"parent_id\") AS ("));
    /// ```
    pub fn recursive(
        name: impl Into<String>,
        base: SelectQuery<O>,
        step: impl FnOnce(&Self) -> SelectQuery<O>,
    ) -> Self {
        let columns = projection_names(&base.ast.projection);
        let mut cte = Self::from_definition(CommonTableExpression {
            name: Identifier::new(name),
            columns,
            query: CteQuery::Select(Box::new(base.ast.clone())),
        });
        let step = step(&cte);
        cte.definition.query = CteQuery::Recursive {
            base: Box::new(base.ast),
            recursive: Box::new(step.ast),
        };
        cte
    }

    fn from_definition(definition: CommonTableExpression) -> Self {
        Self {
            definition,
            marker: PhantomData,
        }
    }

    /// The CTE as a table, for `from` and joins.
    pub fn table(&self) -> Table {
        Table::new(self.definition.name.as_str())
    }

    fn names(&self) -> &[Identifier] {
        &self.definition.columns
    }
}

impl<O: RowColumns> Cte<O> {
    /// The typed columns of a CTE with a tuple projection.
    pub fn columns(&self) -> O::Columns {
        O::columns(&self.table(), self.names())
    }
}

impl<O: Decode> Cte<O> {
    /// The typed column of a CTE with a single-item projection.
    pub fn column(&self) -> Column<O> {
        let name = self
            .names()
            .first()
            .map_or("column1", Identifier::as_str)
            .to_owned();
        Column::new(self.table(), name)
    }
}

impl<O> Clone for Cte<O> {
    fn clone(&self) -> Self {
        Self::from_definition(self.definition.clone())
    }
}

impl<O> fmt::Debug for Cte<O> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_tuple("Cte")
            .field(&self.definition)
            .finish()
    }
}
