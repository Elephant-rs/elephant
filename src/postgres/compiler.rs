use crate::ast::{
    Assignment, BinaryOperator, ColumnRef, CommonTableExpression, Comparison, ConflictAction,
    ConflictTarget, CopyAst, CopyDirection, CopyFormat, CteQuery, DeleteAst, Direction, Distinct,
    Expression, InsertAst, InsertSource, JoinCondition, JoinKind, LockClause, LockStrength,
    Logical, Nulls, OrderItem, Projection, Quantifier, RowFilter, SelectAst, SelectItem,
    SetOperator, SqlValueFunction, TableSource, UpdateAst, WindowSpec,
};
use crate::schema::{Identifier, Table};
use crate::value::Value;

use super::CompileError;

pub type Parameter = Value;

/// SQL and ordered values produced by PostgreSQL compilation.
#[derive(Clone, Debug, PartialEq)]
pub struct CompiledQuery {
    pub sql: String,
    pub parameters: Vec<Parameter>,
}

#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct PostgresCompiler;

impl PostgresCompiler {
    pub(crate) const fn new() -> Self {
        Self
    }

    pub(crate) fn compile(&self, query: &SelectAst) -> Result<CompiledQuery, CompileError> {
        Self::run(|state| state.select(query))
    }

    pub(crate) fn compile_insert(&self, query: &InsertAst) -> Result<CompiledQuery, CompileError> {
        Self::run(|state| state.insert(query))
    }

    pub(crate) fn compile_update(&self, query: &UpdateAst) -> Result<CompiledQuery, CompileError> {
        Self::run(|state| state.update(query))
    }

    pub(crate) fn compile_delete(&self, query: &DeleteAst) -> Result<CompiledQuery, CompileError> {
        Self::run(|state| state.delete(query))
    }

    pub(crate) fn compile_copy(&self, query: &CopyAst) -> Result<CompiledQuery, CompileError> {
        Self::run(|state| {
            state.copy(query);
            Ok(())
        })
    }

    fn run(
        statement: impl FnOnce(&mut Compilation) -> Result<(), CompileError>,
    ) -> Result<CompiledQuery, CompileError> {
        let mut state = Compilation {
            sql: String::new(),
            parameters: Vec::new(),
        };
        statement(&mut state)?;
        Ok(CompiledQuery {
            sql: state.sql,
            parameters: state.parameters,
        })
    }
}

const PRECEDENCE_OR: u8 = 1;
const PRECEDENCE_AND: u8 = 2;
const PRECEDENCE_NOT: u8 = 3;
const PRECEDENCE_PREDICATE: u8 = 4;
const PRECEDENCE_ATOM: u8 = 5;

/// The state of one compilation. Subqueries are compiled into the same state
/// so parameter numbering stays global to the statement.
struct Compilation {
    sql: String,
    parameters: Vec<Parameter>,
}

impl Compilation {
    fn select(&mut self, query: &SelectAst) -> Result<(), CompileError> {
        if query.from.is_none() {
            if !query.joins.is_empty() {
                return Err(CompileError::JoinWithoutFrom);
            }
            if matches!(
                query.projection,
                Projection::All | Projection::ItemsAndAll(_)
            ) {
                return Err(CompileError::WildcardWithoutFrom);
            }
        }

        self.with(&query.with)?;
        self.sql.push_str("SELECT ");

        match &query.distinct {
            None => {}
            Some(Distinct::Rows) => self.sql.push_str("DISTINCT "),
            Some(Distinct::On(expressions)) => {
                self.sql.push_str("DISTINCT ON (");
                self.expression_list(expressions)?;
                self.sql.push_str(") ");
            }
        }

        self.projection(&query.projection)?;

        if let Some(source) = &query.from {
            self.sql.push_str(" FROM ");
            self.source(source)?;
        }

        for join in &query.joins {
            self.sql.push_str(match join.kind {
                JoinKind::Inner => " INNER JOIN ",
                JoinKind::Left => " LEFT JOIN ",
                JoinKind::Right => " RIGHT JOIN ",
                JoinKind::Full => " FULL JOIN ",
                JoinKind::Cross => " CROSS JOIN ",
            });
            self.source(&join.source)?;
            match &join.condition {
                None => {}
                Some(JoinCondition::On(on)) => {
                    self.sql.push_str(" ON ");
                    self.expression(on, 0)?;
                }
                Some(JoinCondition::Using(columns)) => {
                    self.sql.push_str(" USING (");
                    self.column_names(columns);
                    self.sql.push(')');
                }
            }
        }

        if let Some(selection) = &query.selection {
            self.sql.push_str(" WHERE ");
            self.expression(selection, 0)?;
        }

        if !query.group_by.is_empty() {
            self.sql.push_str(" GROUP BY ");
            self.expression_list(&query.group_by)?;
        }

        if let Some(having) = &query.having {
            self.sql.push_str(" HAVING ");
            self.expression(having, 0)?;
        }

        for (operator, operand) in &query.compound {
            self.sql.push_str(match operator {
                SetOperator::Union => " UNION (",
                SetOperator::UnionAll => " UNION ALL (",
                SetOperator::Intersect => " INTERSECT (",
                SetOperator::Except => " EXCEPT (",
            });
            self.select(operand)?;
            self.sql.push(')');
        }

        if !query.order_by.is_empty() {
            self.sql.push_str(" ORDER BY ");
            if query.compound.is_empty() {
                self.order_items(&query.order_by)?;
            } else {
                self.result_order_items(query)?;
            }
        }

        if let Some(limit) = query.limit {
            self.sql.push_str(" LIMIT ");
            self.sql.push_str(&limit.get().to_string());
        }

        if let Some(offset) = query.offset {
            self.sql.push_str(" OFFSET ");
            self.sql.push_str(&offset.get().to_string());
        }

        if !query.locking.is_empty() && !query.compound.is_empty() {
            return Err(CompileError::LockingWithSetOperation);
        }
        for clause in &query.locking {
            self.lock_clause(clause)?;
        }

        Ok(())
    }

    fn copy(&mut self, query: &CopyAst) {
        // COPY takes a table name, never an alias.
        self.sql.push_str("COPY ");
        if let Some(schema) = &query.table.schema {
            self.identifier(schema);
            self.sql.push('.');
        }
        self.identifier(&query.table.name);
        if !query.columns.is_empty() {
            self.sql.push_str(" (");
            self.column_names(&query.columns);
            self.sql.push(')');
        }
        self.sql.push_str(match query.direction {
            CopyDirection::FromStdin => " FROM STDIN",
            CopyDirection::ToStdout => " TO STDOUT",
        });
        self.sql.push_str(match query.format {
            CopyFormat::Text => " (FORMAT text",
            CopyFormat::Csv => " (FORMAT csv",
        });
        if query.header {
            self.sql.push_str(", HEADER true");
        }
        self.sql.push(')');
    }

    /// `WITH [RECURSIVE] name (columns) AS (query), ...`. `RECURSIVE` applies
    /// to the whole list, as in PostgreSQL.
    fn with(&mut self, ctes: &[CommonTableExpression]) -> Result<(), CompileError> {
        if ctes.is_empty() {
            return Ok(());
        }
        self.sql.push_str("WITH ");
        if ctes
            .iter()
            .any(|cte| matches!(cte.query, CteQuery::Recursive { .. }))
        {
            self.sql.push_str("RECURSIVE ");
        }
        for (index, cte) in ctes.iter().enumerate() {
            if index > 0 {
                self.sql.push_str(", ");
            }
            self.identifier(&cte.name);
            if !cte.columns.is_empty() {
                self.sql.push_str(" (");
                self.column_names(&cte.columns);
                self.sql.push(')');
            }
            self.sql.push_str(" AS (");
            match &cte.query {
                CteQuery::Select(query) => self.select(query)?,
                CteQuery::Insert(query) => self.insert(query)?,
                CteQuery::Update(query) => self.update(query)?,
                CteQuery::Delete(query) => self.delete(query)?,
                CteQuery::Recursive { base, recursive } => {
                    self.select(base)?;
                    self.sql.push_str(" UNION ALL ");
                    self.select(recursive)?;
                }
            }
            self.sql.push(')');
        }
        self.sql.push(' ');
        Ok(())
    }

    fn source(&mut self, source: &TableSource) -> Result<(), CompileError> {
        match source {
            TableSource::Table(table) => self.table_source(table),
            TableSource::Subquery {
                query,
                alias,
                columns,
                lateral,
            } => {
                if *lateral {
                    self.sql.push_str("LATERAL ");
                }
                self.sql.push('(');
                self.select(query)?;
                self.sql.push_str(") AS ");
                self.identifier(alias);
                if !columns.is_empty() {
                    self.sql.push_str(" (");
                    self.column_names(columns);
                    self.sql.push(')');
                }
            }
        }
        Ok(())
    }

    fn order_items(&mut self, items: &[OrderItem]) -> Result<(), CompileError> {
        for (index, ordering) in items.iter().enumerate() {
            if index > 0 {
                self.sql.push_str(", ");
            }
            self.expression(&ordering.expression, 0)?;
            self.order_suffix(ordering);
        }
        Ok(())
    }

    /// `ORDER BY` of a `UNION`, `INTERSECT` or `EXCEPT`. PostgreSQL only
    /// accepts output columns there, not table-qualified expressions, so each
    /// item is written as the position of the projection item it matches.
    fn result_order_items(&mut self, query: &SelectAst) -> Result<(), CompileError> {
        let Projection::Items(items) = &query.projection else {
            return Err(CompileError::SetOperationOrderNotProjected);
        };
        for (index, ordering) in query.order_by.iter().enumerate() {
            let position = items
                .iter()
                .position(|item| item.expression == ordering.expression)
                .ok_or(CompileError::SetOperationOrderNotProjected)?;
            if index > 0 {
                self.sql.push_str(", ");
            }
            self.sql.push_str(&(position + 1).to_string());
            self.order_suffix(ordering);
        }
        Ok(())
    }

    fn order_suffix(&mut self, ordering: &OrderItem) {
        self.sql.push_str(match ordering.direction {
            Direction::Asc => " ASC",
            Direction::Desc => " DESC",
        });
        match ordering.nulls {
            None => {}
            Some(Nulls::First) => self.sql.push_str(" NULLS FIRST"),
            Some(Nulls::Last) => self.sql.push_str(" NULLS LAST"),
        }
    }

    fn lock_clause(&mut self, clause: &LockClause) -> Result<(), CompileError> {
        let Some(strength) = clause.strength else {
            return Err(CompileError::LockModifierWithoutLock);
        };
        if clause.nowait && clause.skip_locked {
            return Err(CompileError::ConflictingLockWait);
        }
        self.sql.push_str(match strength {
            LockStrength::Update => " FOR UPDATE",
            LockStrength::NoKeyUpdate => " FOR NO KEY UPDATE",
            LockStrength::Share => " FOR SHARE",
            LockStrength::KeyShare => " FOR KEY SHARE",
        });
        // OF names FROM items, which are referenced by alias when aliased.
        for (index, table) in clause.of.iter().enumerate() {
            self.sql.push_str(if index == 0 { " OF " } else { ", " });
            self.identifier(table.alias.as_ref().unwrap_or(&table.name));
        }
        if clause.nowait {
            self.sql.push_str(" NOWAIT");
        }
        if clause.skip_locked {
            self.sql.push_str(" SKIP LOCKED");
        }
        Ok(())
    }

    fn window(&mut self, window: &WindowSpec) -> Result<(), CompileError> {
        self.sql.push_str(" OVER (");
        if !window.partition_by.is_empty() {
            self.sql.push_str("PARTITION BY ");
            self.expression_list(&window.partition_by)?;
        }
        if !window.order_by.is_empty() {
            if !window.partition_by.is_empty() {
                self.sql.push(' ');
            }
            self.sql.push_str("ORDER BY ");
            self.order_items(&window.order_by)?;
        }
        self.sql.push(')');
        Ok(())
    }

    fn projection(&mut self, projection: &Projection) -> Result<(), CompileError> {
        match projection {
            Projection::All => self.sql.push('*'),
            Projection::Items(items) => self.select_items(items)?,
            Projection::ItemsAndAll(items) => {
                self.select_items(items)?;
                self.sql.push_str(", *");
            }
        }
        Ok(())
    }

    fn select_items(&mut self, items: &[SelectItem]) -> Result<(), CompileError> {
        for (index, item) in items.iter().enumerate() {
            if index > 0 {
                self.sql.push_str(", ");
            }
            self.expression(&item.expression, 0)?;
            if let Some(alias) = &item.alias {
                self.sql.push_str(" AS ");
                self.identifier(alias);
            }
        }
        Ok(())
    }

    fn insert(&mut self, query: &InsertAst) -> Result<(), CompileError> {
        self.sql.push_str("INSERT INTO ");
        self.table_source(&query.table);

        match &query.source {
            InsertSource::DefaultValues => self.sql.push_str(" DEFAULT VALUES"),
            InsertSource::Values(rows) => {
                let Some(first) = rows.first() else {
                    return Err(CompileError::EmptyInsert);
                };
                for (index, row) in rows.iter().enumerate().skip(1) {
                    let same_columns = row.len() == first.len()
                        && row
                            .iter()
                            .zip(first)
                            .all(|(left, right)| left.column == right.column);
                    if !same_columns {
                        return Err(CompileError::InconsistentInsertRow { row: index });
                    }
                }

                self.sql.push_str(" (");
                self.column_names(first.iter().map(|assignment| &assignment.column));
                self.sql.push_str(") VALUES ");
                for (index, row) in rows.iter().enumerate() {
                    if index > 0 {
                        self.sql.push_str(", ");
                    }
                    self.sql.push('(');
                    for (position, assignment) in row.iter().enumerate() {
                        if position > 0 {
                            self.sql.push_str(", ");
                        }
                        self.expression(&assignment.value, 0)?;
                    }
                    self.sql.push(')');
                }
            }
            InsertSource::Select { columns, query } => {
                self.sql.push_str(" (");
                self.column_names(columns);
                self.sql.push_str(") ");
                self.select(query)?;
            }
        }

        if let Some(conflict) = &query.on_conflict {
            self.sql.push_str(" ON CONFLICT");
            match &conflict.target {
                None => {}
                Some(ConflictTarget::Columns(columns)) => {
                    self.sql.push_str(" (");
                    self.column_names(columns);
                    self.sql.push(')');
                }
                Some(ConflictTarget::Constraint(name)) => {
                    self.sql.push_str(" ON CONSTRAINT ");
                    self.identifier(name);
                }
            }
            match &conflict.action {
                ConflictAction::Nothing => self.sql.push_str(" DO NOTHING"),
                ConflictAction::Update {
                    assignments,
                    selection,
                } => {
                    self.sql.push_str(" DO UPDATE SET ");
                    self.assignments(assignments)?;
                    if let Some(selection) = selection {
                        self.sql.push_str(" WHERE ");
                        self.expression(selection, 0)?;
                    }
                }
            }
        }

        self.returning(query.returning.as_ref())
    }

    fn update(&mut self, query: &UpdateAst) -> Result<(), CompileError> {
        self.sql.push_str("UPDATE ");
        self.table_source(&query.table);
        self.sql.push_str(" SET ");
        self.assignments(&query.assignments)?;
        self.table_list(" FROM ", &query.from);
        self.filter(&query.filter)?;
        self.returning(query.returning.as_ref())
    }

    fn delete(&mut self, query: &DeleteAst) -> Result<(), CompileError> {
        self.sql.push_str("DELETE FROM ");
        self.table_source(&query.table);
        self.table_list(" USING ", &query.using);
        self.filter(&query.filter)?;
        self.returning(query.returning.as_ref())
    }

    /// `SET` targets are bare column names: PostgreSQL rejects qualified ones.
    fn assignments(&mut self, assignments: &[Assignment]) -> Result<(), CompileError> {
        for (index, assignment) in assignments.iter().enumerate() {
            if index > 0 {
                self.sql.push_str(", ");
            }
            self.identifier(&assignment.column);
            self.sql.push_str(" = ");
            self.expression(&assignment.value, 0)?;
        }
        Ok(())
    }

    /// Column lists of INSERT and ON CONFLICT, which PostgreSQL requires
    /// unqualified.
    fn column_names<'a>(&mut self, columns: impl IntoIterator<Item = &'a Identifier>) {
        for (index, column) in columns.into_iter().enumerate() {
            if index > 0 {
                self.sql.push_str(", ");
            }
            self.identifier(column);
        }
    }

    fn table_list(&mut self, keyword: &str, tables: &[Table]) {
        for (index, table) in tables.iter().enumerate() {
            self.sql.push_str(if index == 0 { keyword } else { ", " });
            self.table_source(table);
        }
    }

    fn filter(&mut self, filter: &RowFilter) -> Result<(), CompileError> {
        match filter {
            RowFilter::Where(selection) => {
                self.sql.push_str(" WHERE ");
                self.expression(selection, 0)
            }
            RowFilter::AllRows => Ok(()),
        }
    }

    fn returning(&mut self, returning: Option<&Projection>) -> Result<(), CompileError> {
        if let Some(projection) = returning {
            self.sql.push_str(" RETURNING ");
            self.projection(projection)?;
        }
        Ok(())
    }

    /// A table in FROM or JOIN, with its alias when it has one.
    fn table_source(&mut self, table: &Table) {
        if let Some(schema) = &table.schema {
            self.identifier(schema);
            self.sql.push('.');
        }
        self.identifier(&table.name);
        if let Some(alias) = &table.alias {
            self.sql.push_str(" AS ");
            self.identifier(alias);
        }
    }

    /// An aliased table can only be referenced by its alias in PostgreSQL.
    fn column(&mut self, column: &ColumnRef) {
        match &column.table.alias {
            Some(alias) => self.identifier(alias),
            None => {
                if let Some(schema) = &column.table.schema {
                    self.identifier(schema);
                    self.sql.push('.');
                }
                self.identifier(&column.table.name);
            }
        }
        self.sql.push('.');
        self.identifier(&column.name);
    }

    fn identifier(&mut self, identifier: &Identifier) {
        push_identifier(&mut self.sql, identifier);
    }

    fn parameter(&mut self, value: &Value) {
        self.parameters.push(value.clone());
        self.sql.push('$');
        self.sql.push_str(&self.parameters.len().to_string());
    }

    fn expression_list(&mut self, expressions: &[Expression]) -> Result<(), CompileError> {
        for (index, expression) in expressions.iter().enumerate() {
            if index > 0 {
                self.sql.push_str(", ");
            }
            self.expression(expression, 0)?;
        }
        Ok(())
    }

    fn expression(
        &mut self,
        expression: &Expression,
        parent_precedence: u8,
    ) -> Result<(), CompileError> {
        let precedence = precedence(expression);
        let parenthesized = precedence < parent_precedence;
        if parenthesized {
            self.sql.push('(');
        }

        match expression {
            Expression::Column(column) => self.column(column),
            Expression::Excluded(column) => {
                self.sql.push_str("EXCLUDED.");
                self.identifier(column);
            }
            Expression::Parameter(value) => self.parameter(value),
            Expression::Comparison {
                operator,
                left,
                right,
            } => {
                self.expression(left, PRECEDENCE_ATOM)?;
                self.sql.push_str(comparison_operator(*operator));
                self.expression(right, PRECEDENCE_ATOM)?;
            }
            Expression::Logical {
                operator,
                left,
                right,
            } => {
                self.expression(left, precedence)?;
                self.sql.push_str(match operator {
                    Logical::And => " AND ",
                    Logical::Or => " OR ",
                });
                self.expression(right, precedence + 1)?;
            }
            Expression::IsNull { operand, negated } => {
                self.expression(operand, PRECEDENCE_ATOM)?;
                self.sql
                    .push_str(if *negated { " IS NOT NULL" } else { " IS NULL" });
            }
            Expression::Like {
                operand,
                pattern,
                case_insensitive,
            } => {
                self.expression(operand, PRECEDENCE_ATOM)?;
                self.sql.push_str(if *case_insensitive {
                    " ILIKE "
                } else {
                    " LIKE "
                });
                self.expression(pattern, PRECEDENCE_ATOM)?;
            }
            Expression::InList { values, .. } if values.is_empty() => {
                self.sql.push_str("FALSE");
            }
            Expression::InList { operand, values } => {
                self.expression(operand, PRECEDENCE_ATOM)?;
                self.sql.push_str(" IN (");
                self.expression_list(values)?;
                self.sql.push(')');
            }
            Expression::InSubquery { operand, query } => {
                self.expression(operand, PRECEDENCE_ATOM)?;
                self.sql.push_str(" IN (");
                self.select(query)?;
                self.sql.push(')');
            }
            Expression::Function { name, arguments } => {
                self.sql.push_str(name.as_str());
                self.sql.push('(');
                self.expression_list(arguments)?;
                self.sql.push(')');
            }
            Expression::CountAll => self.sql.push_str("COUNT(*)"),
            Expression::SqlValueFunction(SqlValueFunction::CurrentDate) => {
                self.sql.push_str("CURRENT_DATE");
            }
            Expression::Not(operand) => {
                self.sql.push_str("NOT ");
                self.expression(operand, PRECEDENCE_NOT)?;
            }
            Expression::Between { operand, low, high } => {
                self.expression(operand, PRECEDENCE_ATOM)?;
                self.sql.push_str(" BETWEEN ");
                self.expression(low, PRECEDENCE_ATOM)?;
                self.sql.push_str(" AND ");
                self.expression(high, PRECEDENCE_ATOM)?;
            }
            Expression::Exists(query) => {
                self.sql.push_str("EXISTS (");
                self.select(query)?;
                self.sql.push(')');
            }
            Expression::Subquery(query) => {
                self.sql.push('(');
                self.select(query)?;
                self.sql.push(')');
            }
            Expression::Quantified {
                operand,
                operator,
                quantifier,
                array,
            } => {
                self.expression(operand, PRECEDENCE_ATOM)?;
                self.sql.push_str(comparison_operator(*operator));
                self.sql.push_str(match quantifier {
                    Quantifier::Any => "ANY (",
                    Quantifier::All => "ALL (",
                });
                self.expression(array, 0)?;
                self.sql.push(')');
            }
            Expression::Binary {
                operator,
                left,
                right,
            } => {
                self.expression(left, PRECEDENCE_ATOM)?;
                self.sql.push_str(match operator {
                    BinaryOperator::Add => " + ",
                    BinaryOperator::Subtract => " - ",
                    BinaryOperator::Multiply => " * ",
                    BinaryOperator::Divide => " / ",
                    BinaryOperator::Modulo => " % ",
                    BinaryOperator::Concat => " || ",
                    BinaryOperator::JsonGet => " -> ",
                    BinaryOperator::JsonGetText => " ->> ",
                    BinaryOperator::JsonPath => " #> ",
                    BinaryOperator::JsonPathText => " #>> ",
                    BinaryOperator::Contains => " @> ",
                    BinaryOperator::ContainedBy => " <@ ",
                    BinaryOperator::HasKey => " ? ",
                    BinaryOperator::HasAnyKey => " ?| ",
                    BinaryOperator::HasAllKeys => " ?& ",
                });
                self.expression(right, PRECEDENCE_ATOM)?;
            }
            Expression::Cast { operand, target } => {
                self.sql.push_str("CAST(");
                self.expression(operand, 0)?;
                self.sql.push_str(" AS ");
                self.sql.push_str(&target.name());
                self.sql.push(')');
            }
            Expression::Case {
                branches,
                otherwise,
            } => {
                self.sql.push_str("CASE");
                for (condition, result) in branches {
                    self.sql.push_str(" WHEN ");
                    self.expression(condition, 0)?;
                    self.sql.push_str(" THEN ");
                    self.expression(result, 0)?;
                }
                if let Some(otherwise) = otherwise {
                    self.sql.push_str(" ELSE ");
                    self.expression(otherwise, 0)?;
                }
                self.sql.push_str(" END");
            }
            Expression::Filter {
                aggregate,
                predicate,
            } => {
                self.expression(aggregate, PRECEDENCE_ATOM)?;
                self.sql.push_str(" FILTER (WHERE ");
                self.expression(predicate, 0)?;
                self.sql.push(')');
            }
            Expression::Window { function, window } => {
                self.expression(function, PRECEDENCE_ATOM)?;
                self.window(window)?;
            }
        }

        if parenthesized {
            self.sql.push(')');
        }
        Ok(())
    }
}

fn comparison_operator(operator: Comparison) -> &'static str {
    match operator {
        Comparison::Eq => " = ",
        Comparison::Ne => " <> ",
        Comparison::Gt => " > ",
        Comparison::Gte => " >= ",
        Comparison::Lt => " < ",
        Comparison::Lte => " <= ",
        Comparison::IsDistinctFrom => " IS DISTINCT FROM ",
        Comparison::IsNotDistinctFrom => " IS NOT DISTINCT FROM ",
    }
}

fn precedence(expression: &Expression) -> u8 {
    match expression {
        Expression::Logical {
            operator: Logical::Or,
            ..
        } => PRECEDENCE_OR,
        Expression::Logical {
            operator: Logical::And,
            ..
        } => PRECEDENCE_AND,
        Expression::InList { values, .. } if values.is_empty() => PRECEDENCE_ATOM,
        Expression::Not(_) => PRECEDENCE_NOT,
        Expression::Comparison { .. }
        | Expression::IsNull { .. }
        | Expression::Like { .. }
        | Expression::InList { .. }
        | Expression::InSubquery { .. }
        | Expression::Between { .. }
        | Expression::Quantified { .. }
        | Expression::Binary { .. } => PRECEDENCE_PREDICATE,
        Expression::Column(_)
        | Expression::Excluded(_)
        | Expression::Parameter(_)
        | Expression::Function { .. }
        | Expression::CountAll
        | Expression::SqlValueFunction(_)
        | Expression::Exists(_)
        | Expression::Subquery(_)
        | Expression::Cast { .. }
        | Expression::Case { .. }
        | Expression::Filter { .. }
        | Expression::Window { .. } => PRECEDENCE_ATOM,
    }
}

/// Writes a quoted identifier, doubling embedded quotes.
pub(crate) fn push_identifier(sql: &mut String, identifier: &Identifier) {
    sql.push('"');
    for character in identifier.as_str().chars() {
        if character == '"' {
            sql.push_str("\"\"");
        } else {
            sql.push(character);
        }
    }
    sql.push('"');
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ast::NonNegative;

    fn column(table: &str, name: &str) -> Expression {
        Expression::Column(ColumnRef {
            table: Table::new(table),
            name: Identifier::new(name),
        })
    }

    #[test]
    fn compiler_quotes_embedded_identifier_quotes() {
        let mut query = SelectAst::new(Projection::All);
        query.from = Some(TableSource::Table(Table::new("some\"table")));

        let compiled = PostgresCompiler::new().compile(&query);

        assert_eq!(
            compiled.map(|query| query.sql),
            Ok("SELECT * FROM \"some\"\"table\"".to_owned())
        );
    }

    #[test]
    fn compiler_state_is_local_to_each_operation() {
        let mut query = SelectAst::new(Projection::Items(vec![SelectItem {
            expression: column("users", "id"),
            alias: None,
        }]));
        query.from = Some(TableSource::Table(Table::new("users")));
        query.selection = Some(Expression::Comparison {
            operator: Comparison::Eq,
            left: Box::new(column("users", "id")),
            right: Box::new(Expression::Parameter(Value::Int4(1))),
        });
        query.limit = Some(NonNegative::new(1));

        let compiler = PostgresCompiler::new();
        assert_eq!(compiler.compile(&query), compiler.compile(&query));
    }

    #[test]
    fn nested_comparisons_are_parenthesized() {
        let inner = Expression::Comparison {
            operator: Comparison::Eq,
            left: Box::new(column("t", "a")),
            right: Box::new(column("t", "b")),
        };
        let mut query = SelectAst::new(Projection::All);
        query.from = Some(TableSource::Table(Table::new("t")));
        query.selection = Some(Expression::Comparison {
            operator: Comparison::Eq,
            left: Box::new(inner),
            right: Box::new(Expression::Parameter(Value::Bool(true))),
        });

        let compiled = PostgresCompiler::new().compile(&query);

        assert_eq!(
            compiled.map(|query| query.sql),
            Ok("SELECT * FROM \"t\" WHERE (\"t\".\"a\" = \"t\".\"b\") = $1".to_owned())
        );
    }
}
