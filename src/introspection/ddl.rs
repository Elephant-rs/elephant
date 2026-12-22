//! Renders schema changes as PostgreSQL DDL.
//!
//! DDL lives here rather than in the query compiler: it is rendered from
//! the schema model, not from a query AST, and it never has parameters.
//! Identifiers are always quoted. Types, defaults and expressions are SQL
//! text from the model, written as they are.

use std::error::Error as StdError;
use std::fmt;

use super::diff::Change;
use super::model::{
    ColumnDefault, ColumnDefinition, ForeignKeyDefinition, Identity, IndexDefinition, IndexKey,
    QualifiedName, ReferentialAction, SequenceDefinition, TableDefinition,
};
use crate::postgres::push_identifier;
use crate::schema::Identifier;

/// A change that has no DDL.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum DdlError {
    /// A constraint to drop has no name: dropping needs one, and only a
    /// model read from a database always has them.
    UnnamedConstraint { table: QualifiedName },
    /// Enum labels were removed or reordered, which PostgreSQL cannot do
    /// in place: the type must be recreated by hand.
    EnumLabelsChanged { name: QualifiedName },
}

impl fmt::Display for DdlError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnnamedConstraint { table } => {
                write!(formatter, "cannot drop an unnamed constraint of {table}")
            }
            Self::EnumLabelsChanged { name } => write!(
                formatter,
                "labels of enum {name} were removed or reordered; PostgreSQL can only add labels, so the type must be recreated by hand"
            ),
        }
    }
}

impl StdError for DdlError {}

/// One statement per change, in order, without trailing semicolons.
pub fn statements(changes: &[Change]) -> Result<Vec<String>, DdlError> {
    changes.iter().map(statement).collect()
}

/// The statement for one change.
pub fn statement(change: &Change) -> Result<String, DdlError> {
    Ok(match change {
        Change::CreateExtension(extension) => format!(
            "CREATE EXTENSION IF NOT EXISTS {} WITH SCHEMA {}",
            quote(&extension.name),
            quote(&extension.schema)
        ),
        Change::DropExtension(extension) => format!("DROP EXTENSION {}", quote(&extension.name)),
        Change::CreateEnum(definition) => {
            let labels: Vec<String> = definition
                .labels
                .iter()
                .map(|label| literal(label))
                .collect();
            format!(
                "CREATE TYPE {} AS ENUM ({})",
                qualified(&definition.name),
                labels.join(", ")
            )
        }
        Change::AddEnumValue {
            name,
            value,
            before,
        } => {
            let mut sql = format!(
                "ALTER TYPE {} ADD VALUE {}",
                qualified(name),
                literal(value)
            );
            if let Some(before) = before {
                sql.push_str(" BEFORE ");
                sql.push_str(&literal(before));
            }
            sql
        }
        Change::ChangeEnumLabels { desired, .. } => {
            return Err(DdlError::EnumLabelsChanged {
                name: desired.name.clone(),
            });
        }
        Change::DropEnum(definition) => format!("DROP TYPE {}", qualified(&definition.name)),
        Change::CreateSequence(sequence) => {
            format!(
                "CREATE SEQUENCE {}{}",
                qualified(&sequence.name),
                sequence_options(sequence)
            )
        }
        Change::AlterSequence(sequence) => {
            format!(
                "ALTER SEQUENCE {}{}",
                qualified(&sequence.name),
                sequence_options(sequence)
            )
        }
        Change::DropSequence(sequence) => format!("DROP SEQUENCE {}", qualified(&sequence.name)),
        Change::CreateTable(table) => create_table(table),
        Change::DropTable(name) => format!("DROP TABLE {}", qualified(name)),
        Change::AddColumn { table, column } => {
            alter(table, &format!("ADD COLUMN {}", column_definition(column)))
        }
        Change::DropColumn { table, column } => {
            alter(table, &format!("DROP COLUMN {}", quote(column)))
        }
        Change::AlterColumnType {
            table,
            column,
            desired,
            ..
        } => alter_column(table, column, &format!("TYPE {desired}")),
        Change::SetDefault {
            table,
            column,
            default,
        } => alter_column(table, column, &format!("SET DEFAULT {default}")),
        Change::DropDefault { table, column } => alter_column(table, column, "DROP DEFAULT"),
        Change::SetNotNull { table, column } => alter_column(table, column, "SET NOT NULL"),
        Change::DropNotNull { table, column } => alter_column(table, column, "DROP NOT NULL"),
        Change::AddIdentity {
            table,
            column,
            identity,
        } => alter_column(
            table,
            column,
            &format!("ADD {}", identity_clause(*identity)),
        ),
        Change::SetIdentity {
            table,
            column,
            identity,
        } => {
            let generated = match identity {
                Identity::Always => "SET GENERATED ALWAYS",
                Identity::ByDefault => "SET GENERATED BY DEFAULT",
            };
            alter_column(table, column, generated)
        }
        Change::DropIdentity { table, column } => alter_column(table, column, "DROP IDENTITY"),
        Change::AddPrimaryKey { table, key } => alter(
            table,
            &format!(
                "ADD {}PRIMARY KEY ({})",
                constraint_name(&key.name),
                column_list(&key.columns)
            ),
        ),
        Change::DropPrimaryKey { table, key } => drop_constraint(table, &key.name)?,
        Change::AddForeignKey { table, key } => alter(table, &format!("ADD {}", foreign_key(key))),
        Change::DropForeignKey { table, key } => drop_constraint(table, &key.name)?,
        Change::AddUnique { table, constraint } => alter(
            table,
            &format!(
                "ADD {}UNIQUE ({})",
                constraint_name(&constraint.name),
                column_list(&constraint.columns)
            ),
        ),
        Change::DropUnique { table, constraint } => drop_constraint(table, &constraint.name)?,
        Change::AddCheck { table, constraint } => alter(
            table,
            &format!(
                "ADD {}CHECK ({})",
                constraint_name(&constraint.name),
                constraint.expression
            ),
        ),
        Change::DropCheck { table, constraint } => drop_constraint(table, &constraint.name)?,
        Change::CreateIndex { table, index } => create_index(table, index),
        Change::DropIndex { table, index } => format!(
            "DROP INDEX {}",
            qualified(&QualifiedName::new(
                table.schema.clone(),
                index.name.clone()
            ))
        ),
    })
}

fn create_table(table: &TableDefinition) -> String {
    let mut elements: Vec<String> = table.columns.iter().map(column_definition).collect();
    if let Some(key) = &table.primary_key {
        elements.push(format!(
            "{}PRIMARY KEY ({})",
            constraint_name(&key.name),
            column_list(&key.columns)
        ));
    }
    for constraint in &table.unique_constraints {
        elements.push(format!(
            "{}UNIQUE ({})",
            constraint_name(&constraint.name),
            column_list(&constraint.columns)
        ));
    }
    for constraint in &table.check_constraints {
        elements.push(format!(
            "{}CHECK ({})",
            constraint_name(&constraint.name),
            constraint.expression
        ));
    }
    format!(
        "CREATE TABLE {} (\n    {}\n)",
        qualified(&table.name),
        elements.join(",\n    ")
    )
}

fn column_definition(column: &ColumnDefinition) -> String {
    let mut sql = format!("{} {}", quote(&column.name), column.data_type);
    if let Some(generated) = &column.generated {
        let storage = if generated.stored {
            "STORED"
        } else {
            "VIRTUAL"
        };
        sql.push_str(&format!(
            " GENERATED ALWAYS AS ({}) {storage}",
            generated.expression
        ));
    }
    if let Some(identity) = column.identity {
        sql.push(' ');
        sql.push_str(identity_clause(identity));
    }
    // An unspecified default has no SQL to write; migration generation
    // points it out for review.
    if let Some(ColumnDefault::Sql(default)) = &column.default {
        sql.push_str(" DEFAULT ");
        sql.push_str(default);
    }
    if !column.nullable {
        sql.push_str(" NOT NULL");
    }
    sql
}

fn identity_clause(identity: Identity) -> &'static str {
    match identity {
        Identity::Always => "GENERATED ALWAYS AS IDENTITY",
        Identity::ByDefault => "GENERATED BY DEFAULT AS IDENTITY",
    }
}

fn foreign_key(key: &ForeignKeyDefinition) -> String {
    let mut sql = format!(
        "{}FOREIGN KEY ({}) REFERENCES {} ({})",
        constraint_name(&key.name),
        column_list(&key.columns),
        qualified(&key.references),
        column_list(&key.referenced_columns)
    );
    for (clause, action) in [("ON DELETE", key.on_delete), ("ON UPDATE", key.on_update)] {
        let action = match action {
            ReferentialAction::NoAction => continue,
            ReferentialAction::Restrict => "RESTRICT",
            ReferentialAction::Cascade => "CASCADE",
            ReferentialAction::SetNull => "SET NULL",
            ReferentialAction::SetDefault => "SET DEFAULT",
        };
        sql.push_str(&format!(" {clause} {action}"));
    }
    sql
}

fn create_index(table: &QualifiedName, index: &IndexDefinition) -> String {
    let keys: Vec<String> = index
        .keys
        .iter()
        .map(|key| match key {
            IndexKey::Column(column) => quote(column),
            IndexKey::Expression(expression) => format!("({expression})"),
        })
        .collect();
    let mut sql = format!(
        "CREATE {}INDEX {} ON {} USING {} ({})",
        if index.unique { "UNIQUE " } else { "" },
        quote(&index.name),
        qualified(table),
        index.method,
        keys.join(", ")
    );
    if let Some(predicate) = &index.predicate {
        sql.push_str(" WHERE ");
        sql.push_str(predicate);
    }
    sql
}

fn sequence_options(sequence: &SequenceDefinition) -> String {
    format!(
        " AS {} INCREMENT BY {} MINVALUE {} MAXVALUE {} START WITH {} {}",
        sequence.data_type,
        sequence.increment,
        sequence.min,
        sequence.max,
        sequence.start,
        if sequence.cycle { "CYCLE" } else { "NO CYCLE" }
    )
}

fn alter(table: &QualifiedName, action: &str) -> String {
    format!("ALTER TABLE {} {action}", qualified(table))
}

fn alter_column(table: &QualifiedName, column: &str, action: &str) -> String {
    alter(table, &format!("ALTER COLUMN {} {action}", quote(column)))
}

fn drop_constraint(table: &QualifiedName, name: &Option<String>) -> Result<String, DdlError> {
    match name {
        Some(name) => Ok(alter(table, &format!("DROP CONSTRAINT {}", quote(name)))),
        None => Err(DdlError::UnnamedConstraint {
            table: table.clone(),
        }),
    }
}

fn constraint_name(name: &Option<String>) -> String {
    match name {
        Some(name) => format!("CONSTRAINT {} ", quote(name)),
        None => String::new(),
    }
}

fn column_list(columns: &[String]) -> String {
    columns
        .iter()
        .map(|column| quote(column))
        .collect::<Vec<_>>()
        .join(", ")
}

fn qualified(name: &QualifiedName) -> String {
    format!("{}.{}", quote(&name.schema), quote(&name.name))
}

pub(crate) fn quote(identifier: &str) -> String {
    let mut sql = String::with_capacity(identifier.len() + 2);
    push_identifier(&mut sql, &Identifier::new(identifier));
    sql
}

/// A string constant, as DDL cannot take parameters. Quotes are doubled,
/// which is exact with `standard_conforming_strings`, on by default since
/// PostgreSQL 9.1.
fn literal(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}
