//! Reads the schema model from `pg_catalog`.
//!
//! Types come from `format_type`, and defaults, generation expressions,
//! check constraints and index predicates from `pg_get_expr` and
//! `pg_get_indexdef`: the server's own SQL, kept as text. Objects that
//! belong to an extension are left out, since the extension creates them.

use std::error::Error as StdError;
use std::fmt;

use super::model::{
    CheckConstraint, ColumnDefault, ColumnDefinition, Coverage, DatabaseSchema, EnumDefinition,
    ExtensionDefinition, ForeignKeyDefinition, GeneratedColumn, Identity, IndexDefinition,
    IndexKey, PrimaryKey, QualifiedName, ReferentialAction, SequenceDefinition, TableDefinition,
    UniqueConstraint,
};
use crate::client::Connection;
use crate::decode::{DecodeError, Row};
use crate::error::Error;
use crate::query::RawQuery;

/// The oldest PostgreSQL release introspection supports, as
/// `server_version_num` writes it: 15, the oldest release the PostgreSQL
/// project still supports.
pub const MINIMUM_SERVER_VERSION: i32 = 150_000;

/// A failure while reading the catalog.
#[derive(Debug)]
#[non_exhaustive]
pub enum IntrospectionError {
    /// A catalog query failed or returned a value that could not be decoded.
    Query(Error),
    /// The server is older than [`MINIMUM_SERVER_VERSION`].
    UnsupportedServerVersion { version: i32 },
    /// The catalog held a code this version of Elephant does not know.
    UnexpectedCatalogValue { column: &'static str, value: String },
}

impl fmt::Display for IntrospectionError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Query(error) => write!(formatter, "introspection query failed: {error}"),
            Self::UnsupportedServerVersion { version } => write!(
                formatter,
                "PostgreSQL server_version_num {version} is not supported; introspection needs {MINIMUM_SERVER_VERSION} or later"
            ),
            Self::UnexpectedCatalogValue { column, value } => {
                write!(
                    formatter,
                    "unexpected value {value:?} in catalog column {column}"
                )
            }
        }
    }
}

impl StdError for IntrospectionError {
    fn source(&self) -> Option<&(dyn StdError + 'static)> {
        match self {
            Self::Query(error) => Some(error),
            _ => None,
        }
    }
}

impl From<Error> for IntrospectionError {
    fn from(error: Error) -> Self {
        Self::Query(error)
    }
}

impl From<DecodeError> for IntrospectionError {
    fn from(error: DecodeError) -> Self {
        Self::Query(Error::from(error))
    }
}

/// Reads the tables, enums, sequences and extensions of `schemas` (the
/// `public` schema when empty). System schemas are never read. The result
/// is complete ([`Coverage::COMPLETE`]) and sorted by name.
///
/// The queries run one after the other: run inside a `REPEATABLE READ`
/// transaction for a consistent snapshot while the schema may change.
/// Views, materialized views, triggers, functions and row level security
/// policies are not read.
pub async fn introspect(
    connection: &mut Connection,
    schemas: &[&str],
) -> Result<DatabaseSchema, IntrospectionError> {
    let version: i32 =
        RawQuery::new("SELECT current_setting('server_version_num')::integer".to_owned())
            .one(&mut *connection)
            .await?
            .get(0)?;
    if version < MINIMUM_SERVER_VERSION {
        return Err(IntrospectionError::UnsupportedServerVersion { version });
    }

    let schemas: Vec<String> = if schemas.is_empty() {
        vec!["public".to_owned()]
    } else {
        schemas
            .iter()
            .filter(|schema| !is_system_schema(schema))
            .map(|schema| (*schema).to_owned())
            .collect()
    };

    let mut tables = Vec::new();
    for row in query(connection, TABLES, &schemas).await? {
        tables.push(TableDefinition::new(name(&row, 0, 1)?));
    }
    for row in query(connection, COLUMNS, &schemas).await? {
        let Some(table) = table_mut(&mut tables, &name(&row, 0, 1)?) else {
            continue;
        };
        table.columns.push(column(&row)?);
    }
    for row in query(connection, CONSTRAINTS, &schemas).await? {
        let Some(table) = table_mut(&mut tables, &name(&row, 0, 1)?) else {
            continue;
        };
        constraint(table, &row)?;
    }
    for row in query(connection, INDEXES, &schemas).await? {
        let Some(table) = table_mut(&mut tables, &name(&row, 0, 1)?) else {
            continue;
        };
        table.indexes.push(index(&row)?);
    }

    let mut enums = Vec::new();
    for row in query(connection, ENUMS, &schemas).await? {
        enums.push(EnumDefinition {
            name: name(&row, 0, 1)?,
            labels: row.get(2)?,
        });
    }
    let mut sequences = Vec::new();
    for row in query(connection, SEQUENCES, &schemas).await? {
        sequences.push(SequenceDefinition {
            name: name(&row, 0, 1)?,
            data_type: row.get(2)?,
            start: row.get(3)?,
            increment: row.get(4)?,
            min: row.get(5)?,
            max: row.get(6)?,
            cycle: row.get(7)?,
        });
    }
    let mut extensions = Vec::new();
    for row in query(connection, EXTENSIONS, &schemas).await? {
        extensions.push(ExtensionDefinition {
            name: row.get(0)?,
            schema: row.get(1)?,
        });
    }

    Ok(DatabaseSchema {
        tables,
        enums,
        sequences,
        extensions,
        coverage: Coverage::COMPLETE,
    })
}

fn is_system_schema(schema: &str) -> bool {
    matches!(schema, "pg_catalog" | "information_schema") || schema.starts_with("pg_toast")
}

async fn query(
    connection: &mut Connection,
    sql: &str,
    schemas: &[String],
) -> Result<Vec<Row>, Error> {
    RawQuery::new(sql.to_owned())
        .bind(schemas.to_vec())
        .all(connection)
        .await
}

fn name(row: &Row, schema: usize, name: usize) -> Result<QualifiedName, DecodeError> {
    Ok(QualifiedName::new(
        row.get::<String, _>(schema)?,
        row.get::<String, _>(name)?,
    ))
}

fn table_mut<'t>(
    tables: &'t mut [TableDefinition],
    name: &QualifiedName,
) -> Option<&'t mut TableDefinition> {
    tables.iter_mut().find(|table| table.name == *name)
}

fn column(row: &Row) -> Result<ColumnDefinition, IntrospectionError> {
    let mut column = ColumnDefinition::new(
        row.get::<String, _>(2)?,
        row.get::<String, _>(3)?,
        !row.get::<bool, _>(4)?,
    );
    let expression: Option<String> = row.get(5)?;
    let identity: String = row.get(6)?;
    let generated: String = row.get(7)?;
    column.identity = match identity.as_str() {
        "" => None,
        "a" => Some(Identity::Always),
        "d" => Some(Identity::ByDefault),
        _ => return Err(unexpected("pg_attribute.attidentity", identity)),
    };
    match generated.as_str() {
        "" => column.default = expression.map(ColumnDefault::Sql),
        "s" | "v" => {
            column.generated = Some(GeneratedColumn {
                expression: expression.unwrap_or_default(),
                stored: generated == "s",
            });
        }
        _ => return Err(unexpected("pg_attribute.attgenerated", generated)),
    }
    Ok(column)
}

fn constraint(table: &mut TableDefinition, row: &Row) -> Result<(), IntrospectionError> {
    let name: String = row.get(2)?;
    let kind: String = row.get(3)?;
    let columns: Vec<String> = row.get(4)?;
    match kind.as_str() {
        "p" => {
            table.primary_key = Some(PrimaryKey {
                name: Some(name),
                columns,
            });
        }
        "u" => table.unique_constraints.push(UniqueConstraint {
            name: Some(name),
            columns,
        }),
        "c" => table.check_constraints.push(CheckConstraint {
            name: Some(name),
            expression: row.get(10)?,
        }),
        "f" => table.foreign_keys.push(ForeignKeyDefinition {
            name: Some(name),
            columns,
            references: QualifiedName::new(row.get::<String, _>(5)?, row.get::<String, _>(6)?),
            referenced_columns: row.get(7)?,
            on_delete: action("pg_constraint.confdeltype", row.get(8)?)?,
            on_update: action("pg_constraint.confupdtype", row.get(9)?)?,
        }),
        _ => return Err(unexpected("pg_constraint.contype", kind)),
    }
    Ok(())
}

fn action(column: &'static str, code: String) -> Result<ReferentialAction, IntrospectionError> {
    Ok(match code.as_str() {
        "a" => ReferentialAction::NoAction,
        "r" => ReferentialAction::Restrict,
        "c" => ReferentialAction::Cascade,
        "n" => ReferentialAction::SetNull,
        "d" => ReferentialAction::SetDefault,
        _ => return Err(unexpected(column, code)),
    })
}

fn index(row: &Row) -> Result<IndexDefinition, IntrospectionError> {
    let keys: Vec<String> = row.get(5)?;
    let is_column: Vec<bool> = row.get(6)?;
    Ok(IndexDefinition {
        name: row.get(2)?,
        unique: row.get(3)?,
        method: row.get(4)?,
        keys: keys
            .into_iter()
            .zip(is_column)
            .map(|(key, is_column)| {
                if is_column {
                    IndexKey::Column(key)
                } else {
                    IndexKey::Expression(key)
                }
            })
            .collect(),
        predicate: row.get(7)?,
    })
}

fn unexpected(column: &'static str, value: String) -> IntrospectionError {
    IntrospectionError::UnexpectedCatalogValue { column, value }
}

/// Excludes objects created by an extension.
macro_rules! not_from_extension {
    ($catalog:literal, $oid:literal) => {
        concat!(
            "NOT EXISTS (SELECT 1 FROM pg_depend d WHERE d.classid = '",
            $catalog,
            "'::regclass AND d.objid = ",
            $oid,
            " AND d.deptype = 'e')"
        )
    };
}

/// Ordinary and partitioned tables; partitions belong to their parent.
const TABLES: &str = concat!(
    "SELECT n.nspname::text, c.relname::text \
     FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace \
     WHERE c.relkind IN ('r', 'p') AND NOT c.relispartition AND n.nspname = ANY($1) AND ",
    not_from_extension!("pg_class", "c.oid"),
    " ORDER BY 1, 2"
);

const COLUMNS: &str = "SELECT n.nspname::text, c.relname::text, a.attname::text, \
     format_type(a.atttypid, a.atttypmod), a.attnotnull, pg_get_expr(d.adbin, d.adrelid), \
     a.attidentity::text, a.attgenerated::text \
     FROM pg_attribute a \
     JOIN pg_class c ON c.oid = a.attrelid \
     JOIN pg_namespace n ON n.oid = c.relnamespace \
     LEFT JOIN pg_attrdef d ON d.adrelid = a.attrelid AND d.adnum = a.attnum \
     WHERE c.relkind IN ('r', 'p') AND n.nspname = ANY($1) AND a.attnum > 0 AND NOT a.attisdropped \
     ORDER BY 1, 2, a.attnum";

/// Primary key, unique, check and foreign key constraints, with key
/// columns in key order. Inherited constraints are read from the table
/// that defines them.
const CONSTRAINTS: &str = "SELECT n.nspname::text, c.relname::text, con.conname::text, con.contype::text, \
     ARRAY(SELECT a.attname::text FROM unnest(con.conkey) WITH ORDINALITY AS k(number, position) \
           JOIN pg_attribute a ON a.attrelid = con.conrelid AND a.attnum = k.number ORDER BY k.position), \
     fn.nspname::text, fc.relname::text, \
     ARRAY(SELECT a.attname::text FROM unnest(con.confkey) WITH ORDINALITY AS k(number, position) \
           JOIN pg_attribute a ON a.attrelid = con.confrelid AND a.attnum = k.number ORDER BY k.position), \
     con.confdeltype::text, con.confupdtype::text, \
     CASE WHEN con.contype = 'c' THEN pg_get_expr(con.conbin, con.conrelid) END \
     FROM pg_constraint con \
     JOIN pg_class c ON c.oid = con.conrelid \
     JOIN pg_namespace n ON n.oid = c.relnamespace \
     LEFT JOIN pg_class fc ON fc.oid = con.confrelid \
     LEFT JOIN pg_namespace fn ON fn.oid = fc.relnamespace \
     WHERE con.contype IN ('p', 'u', 'c', 'f') AND con.conislocal AND n.nspname = ANY($1) \
     ORDER BY 1, 2, 3";

/// Indexes that do not implement a primary key, unique or exclusion
/// constraint. Keys come in order; a key is a column when its `indkey`
/// entry is not zero.
const INDEXES: &str = "SELECT n.nspname::text, t.relname::text, i.relname::text, ix.indisunique, am.amname::text, \
     ARRAY(SELECT CASE WHEN ix.indkey[k.position - 1] <> 0 \
                  THEN (SELECT a.attname::text FROM pg_attribute a \
                        WHERE a.attrelid = ix.indrelid AND a.attnum = ix.indkey[k.position - 1]) \
                  ELSE pg_get_indexdef(ix.indexrelid, k.position, false) END \
           FROM generate_series(1, ix.indnkeyatts) AS k(position) ORDER BY k.position), \
     ARRAY(SELECT ix.indkey[k.position - 1] <> 0 \
           FROM generate_series(1, ix.indnkeyatts) AS k(position) ORDER BY k.position), \
     pg_get_expr(ix.indpred, ix.indrelid) \
     FROM pg_index ix \
     JOIN pg_class i ON i.oid = ix.indexrelid \
     JOIN pg_class t ON t.oid = ix.indrelid \
     JOIN pg_namespace n ON n.oid = t.relnamespace \
     JOIN pg_am am ON am.oid = i.relam \
     WHERE t.relkind IN ('r', 'p') AND n.nspname = ANY($1) \
       AND NOT EXISTS (SELECT 1 FROM pg_constraint con \
                       WHERE con.conindid = ix.indexrelid AND con.contype IN ('p', 'u', 'x')) \
     ORDER BY 1, 2, 3";

const ENUMS: &str = concat!(
    "SELECT n.nspname::text, t.typname::text, \
     ARRAY(SELECT e.enumlabel::text FROM pg_enum e WHERE e.enumtypid = t.oid ORDER BY e.enumsortorder) \
     FROM pg_type t JOIN pg_namespace n ON n.oid = t.typnamespace \
     WHERE t.typtype = 'e' AND n.nspname = ANY($1) AND ",
    not_from_extension!("pg_type", "t.oid"),
    " ORDER BY 1, 2"
);

/// Sequences that no column or extension owns: `serial` and identity
/// sequences belong to their columns.
const SEQUENCES: &str = "SELECT n.nspname::text, c.relname::text, format_type(s.seqtypid, NULL), \
     s.seqstart, s.seqincrement, s.seqmin, s.seqmax, s.seqcycle \
     FROM pg_sequence s \
     JOIN pg_class c ON c.oid = s.seqrelid \
     JOIN pg_namespace n ON n.oid = c.relnamespace \
     WHERE n.nspname = ANY($1) \
       AND NOT EXISTS (SELECT 1 FROM pg_depend d WHERE d.classid = 'pg_class'::regclass \
                       AND d.objid = c.oid AND d.deptype IN ('a', 'i', 'e')) \
     ORDER BY 1, 2";

/// Extensions installed into the requested schemas.
const EXTENSIONS: &str = "SELECT e.extname::text, n.nspname::text \
     FROM pg_extension e JOIN pg_namespace n ON n.oid = e.extnamespace \
     WHERE n.nspname = ANY($1) ORDER BY 1";
