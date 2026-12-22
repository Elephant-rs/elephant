use std::fmt;
use std::marker::PhantomData;

use crate::ast::{
    self, Distinct, Join, JoinCondition, JoinKind, LockClause, LockStrength, NonNegative,
    SelectAst, SetOperator,
};
use crate::postgres::{CompileError, CompiledQuery, PostgresCompiler};
use crate::schema::{Identifier, PostgresType, Table};

use super::expression_list::expression_list;
use super::source::table_source;
use super::{Cte, Derived, Expression, IntoExpressionList, IntoOrderings, IntoTableSource};

/// A SELECT query under construction.
///
/// `O` is the Rust shape of one projected row, such as `(i32, String)`.
/// Building a query performs no I/O; `to_sql` compiles it offline.
pub struct SelectQuery<O> {
    pub(crate) ast: SelectAst,
    marker: PhantomData<fn() -> O>,
}

impl<O> Clone for SelectQuery<O> {
    fn clone(&self) -> Self {
        Self::new(self.ast.clone())
    }
}

impl<O> fmt::Debug for SelectQuery<O> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_tuple("SelectQuery")
            .field(&self.ast)
            .finish()
    }
}

impl<O> SelectQuery<O> {
    pub(crate) fn new(ast: SelectAst) -> Self {
        Self {
            ast,
            marker: PhantomData,
        }
    }

    /// `SELECT DISTINCT`.
    pub fn distinct(mut self) -> Self {
        self.ast.distinct = Some(Distinct::Rows);
        self
    }

    /// PostgreSQL `SELECT DISTINCT ON (...)`.
    pub fn distinct_on<L: IntoExpressionList>(mut self, expressions: L) -> Self {
        self.ast.distinct = Some(Distinct::On(expression_list(expressions)));
        self
    }

    /// `FROM` a [`Table`], a [`Cte`] or a [`Derived`] table.
    pub fn from<S: IntoTableSource>(mut self, source: S) -> Self {
        self.ast.from = Some(table_source(source));
        self
    }

    pub fn inner_join<S: IntoTableSource>(self, source: S, on: Expression<bool>) -> Self {
        self.join(JoinKind::Inner, source, Some(JoinCondition::On(on.node)))
    }

    pub fn left_join<S: IntoTableSource>(self, source: S, on: Expression<bool>) -> Self {
        self.join(JoinKind::Left, source, Some(JoinCondition::On(on.node)))
    }

    pub fn right_join<S: IntoTableSource>(self, source: S, on: Expression<bool>) -> Self {
        self.join(JoinKind::Right, source, Some(JoinCondition::On(on.node)))
    }

    pub fn full_join<S: IntoTableSource>(self, source: S, on: Expression<bool>) -> Self {
        self.join(JoinKind::Full, source, Some(JoinCondition::On(on.node)))
    }

    /// `CROSS JOIN`: every combination of rows. With a `LATERAL` derived
    /// table, the subquery runs once per row before it.
    pub fn cross_join<S: IntoTableSource>(self, source: S) -> Self {
        self.join(JoinKind::Cross, source, None)
    }

    /// `INNER JOIN ... USING (columns)`, joining on equally named columns.
    pub fn inner_join_using<S, I>(self, source: S, columns: I) -> Self
    where
        S: IntoTableSource,
        I: IntoIterator,
        I::Item: Into<String>,
    {
        self.join(JoinKind::Inner, source, Some(using(columns)))
    }

    /// `LEFT JOIN ... USING (columns)`.
    pub fn left_join_using<S, I>(self, source: S, columns: I) -> Self
    where
        S: IntoTableSource,
        I: IntoIterator,
        I::Item: Into<String>,
    {
        self.join(JoinKind::Left, source, Some(using(columns)))
    }

    fn join<S: IntoTableSource>(
        mut self,
        kind: JoinKind,
        source: S,
        condition: Option<JoinCondition>,
    ) -> Self {
        self.ast.joins.push(Join {
            kind,
            source: table_source(source),
            condition,
        });
        self
    }

    /// Adds a common table expression to this query's `WITH` clause. The
    /// clause is `WITH RECURSIVE` when any of its CTEs is recursive.
    pub fn with<C>(mut self, cte: &Cte<C>) -> Self {
        self.ast.with.push(cte.definition.clone());
        self
    }

    /// Sets the `WHERE` predicate, replacing any previous one. Combine
    /// predicates with `and` and `or`.
    ///
    /// Only predicates are accepted, never strings or non-boolean expressions:
    ///
    /// ```compile_fail
    /// use elephant::{Elephant, Table};
    /// let users = Table::new("users");
    /// let age = users.column::<i32>("age");
    /// let _invalid = Elephant::new().select(&age).from(users).where_(&age);
    /// ```
    ///
    /// ```compile_fail
    /// use elephant::{Elephant, Table};
    /// let users = Table::new("users");
    /// let _invalid = Elephant::new().select_all().from(users).where_("1 = 1");
    /// ```
    pub fn where_(mut self, predicate: Expression<bool>) -> Self {
        self.ast.selection = Some(predicate.node);
        self
    }

    pub fn group_by<L: IntoExpressionList>(mut self, expressions: L) -> Self {
        self.ast.group_by = expression_list(expressions);
        self
    }

    /// Sets the `HAVING` predicate, replacing any previous one. Unlike
    /// `where_`, it also accepts a boolean aggregate such as `bool_and`.
    pub fn having(mut self, predicate: impl Into<Expression<bool>>) -> Self {
        self.ast.having = Some(predicate.into().node);
        self
    }

    pub fn order_by<L: IntoOrderings>(mut self, orderings: L) -> Self {
        self.ast.order_by = super::ordering::order_items(orderings);
        self
    }

    pub fn limit(mut self, value: u64) -> Self {
        self.ast.limit = Some(NonNegative::new(value));
        self
    }

    pub fn offset(mut self, value: u64) -> Self {
        self.ast.offset = Some(NonNegative::new(value));
        self
    }

    /// `UNION`: the rows of both queries, without duplicates. Both must
    /// have the same projection type.
    ///
    /// `order_by`, `limit` and `offset` on the result apply to the combined
    /// rows; `other` is parenthesized, so its own clauses stay with it.
    /// PostgreSQL sorts combined rows only by output columns, so each
    /// ordering must be an item of this query's projection; it is written as
    /// its position (`ORDER BY 1 DESC`). Any other ordering makes `to_sql`
    /// fail with [`CompileError::SetOperationOrderNotProjected`].
    ///
    /// ```compile_fail
    /// use elephant::{Elephant, Table};
    /// let db = Elephant::new();
    /// let users = Table::new("users");
    /// let id = users.column::<i32>("id");
    /// let name = users.column::<String>("name");
    /// let _invalid = db.select(&id).from(users.clone()).union(db.select(&name).from(users));
    /// ```
    pub fn union(self, other: Self) -> Self {
        self.combine(SetOperator::Union, other)
    }

    /// `UNION ALL`: the rows of both queries, duplicates included.
    pub fn union_all(self, other: Self) -> Self {
        self.combine(SetOperator::UnionAll, other)
    }

    /// `INTERSECT`: the rows in both queries.
    pub fn intersect(self, other: Self) -> Self {
        self.combine(SetOperator::Intersect, other)
    }

    /// `EXCEPT`: the rows of this query that are not in `other`.
    pub fn except(self, other: Self) -> Self {
        self.combine(SetOperator::Except, other)
    }

    fn combine(mut self, operator: SetOperator, other: Self) -> Self {
        self.ast.compound.push((operator, other.ast));
        self
    }

    /// `FOR UPDATE`: locks the selected rows against updates, deletes and
    /// other locks until the transaction ends.
    pub fn for_update(self) -> Self {
        self.lock(LockStrength::Update)
    }

    /// `FOR NO KEY UPDATE`: like `FOR UPDATE`, but does not block
    /// `FOR KEY SHARE`, so foreign key checks proceed.
    pub fn for_no_key_update(self) -> Self {
        self.lock(LockStrength::NoKeyUpdate)
    }

    /// `FOR SHARE`: blocks updates and deletes, not other share locks.
    pub fn for_share(self) -> Self {
        self.lock(LockStrength::Share)
    }

    /// `FOR KEY SHARE`: blocks deletes and key updates only.
    pub fn for_key_share(self) -> Self {
        self.lock(LockStrength::KeyShare)
    }

    fn lock(mut self, strength: LockStrength) -> Self {
        self.ast.locking.push(LockClause {
            strength: Some(strength),
            of: Vec::new(),
            nowait: false,
            skip_locked: false,
        });
        self
    }

    /// `OF table`: the last locking clause locks only rows of `table`. Call
    /// it once per table.
    pub fn of(mut self, table: &Table) -> Self {
        self.last_lock().of.push(table.clone());
        self
    }

    /// `NOWAIT`: the last locking clause fails instead of waiting for rows
    /// another transaction locked.
    ///
    /// Combining it with `skip_locked`, or using it before a locking
    /// clause, makes `to_sql` fail with a [`CompileError`].
    pub fn nowait(mut self) -> Self {
        self.last_lock().nowait = true;
        self
    }

    /// `SKIP LOCKED`: the last locking clause skips rows another
    /// transaction locked, as a job queue does.
    pub fn skip_locked(mut self) -> Self {
        self.last_lock().skip_locked = true;
        self
    }

    /// The clause `of`, `nowait` and `skip_locked` modify. Without one, a
    /// clause without strength records the mistake for the compiler.
    fn last_lock(&mut self) -> &mut LockClause {
        if self.ast.locking.is_empty() {
            self.ast.locking.push(LockClause {
                strength: None,
                of: Vec::new(),
                nowait: false,
                skip_locked: false,
            });
        }
        let last = self.ast.locking.len() - 1;
        &mut self.ast.locking[last]
    }

    /// This query as a derived table, `(SELECT ...) AS alias`, for `from`
    /// and joins.
    pub fn alias(self, alias: impl Into<String>) -> Derived<O> {
        Derived::new(self.ast, Identifier::new(alias))
    }

    /// This query as a scalar subquery, `(SELECT ...)`, which is NULL when
    /// it returns no row. It must project a single item.
    ///
    /// ```compile_fail
    /// use elephant::{Elephant, Table};
    /// let db = Elephant::new();
    /// let users = Table::new("users");
    /// let id = users.column::<i32>("id");
    /// let name = users.column::<String>("name");
    /// let _invalid = db.select((&id, &name)).from(users).scalar();
    /// ```
    pub fn scalar(self) -> Expression<O::Nullable>
    where
        O: PostgresType,
    {
        Expression::new(ast::Expression::Subquery(Box::new(self.ast)))
    }

    /// Compiles the query to PostgreSQL SQL and its ordered parameters,
    /// without a database connection.
    pub fn to_sql(&self) -> Result<CompiledQuery, CompileError> {
        PostgresCompiler::new().compile(&self.ast)
    }
}

fn using<I>(columns: I) -> JoinCondition
where
    I: IntoIterator,
    I::Item: Into<String>,
{
    JoinCondition::Using(columns.into_iter().map(Identifier::new).collect())
}
