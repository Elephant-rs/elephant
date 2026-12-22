//! The schema model: what a database contains, independent of whether it
//! was read from a server or declared in Rust.
//!
//! Types, defaults, generation expressions, check expressions and index
//! predicates are SQL text exactly as PostgreSQL prints them
//! (`format_type`, `pg_get_expr`). They are DDL, never values.

use std::fmt;

/// A schema-qualified object name, such as `public.users`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct QualifiedName {
    pub schema: String,
    pub name: String,
}

impl QualifiedName {
    pub fn new(schema: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            schema: schema.into(),
            name: name.into(),
        }
    }
}

impl fmt::Display for QualifiedName {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}.{}", self.schema, self.name)
    }
}

/// For each kind of object, whether a model lists every object of that
/// kind. A model read from a database is complete. A model declared with
/// `#[derive(Table)]` is partial: a database may hold tables, constraints
/// and indexes its structs do not mention.
///
/// The diff only adds an object when the current model is complete for
/// its kind (otherwise it may already exist), and only drops one when the
/// desired model is complete (otherwise it may simply be undeclared).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Coverage {
    pub tables: bool,
    pub foreign_keys: bool,
    pub unique_constraints: bool,
    pub check_constraints: bool,
    pub indexes: bool,
    pub enums: bool,
    pub sequences: bool,
    pub extensions: bool,
}

impl Coverage {
    /// Every kind is complete, as read from a database.
    pub const COMPLETE: Self = Self {
        tables: true,
        foreign_keys: true,
        unique_constraints: true,
        check_constraints: true,
        indexes: true,
        enums: true,
        sequences: true,
        extensions: true,
    };

    /// No kind is complete, as declared in Rust. The columns and primary key
    /// of a listed table are always complete.
    pub const PARTIAL: Self = Self {
        tables: false,
        foreign_keys: false,
        unique_constraints: false,
        check_constraints: false,
        indexes: false,
        enums: false,
        sequences: false,
        extensions: false,
    };
}

/// The schema of a database, or of part of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DatabaseSchema {
    /// Sorted by name.
    pub tables: Vec<TableDefinition>,
    pub enums: Vec<EnumDefinition>,
    pub sequences: Vec<SequenceDefinition>,
    pub extensions: Vec<ExtensionDefinition>,
    pub coverage: Coverage,
}

impl DatabaseSchema {
    /// A model with no objects that describes `coverage`: with
    /// `Coverage::COMPLETE`, an empty database.
    pub fn empty(coverage: Coverage) -> Self {
        Self {
            tables: Vec::new(),
            enums: Vec::new(),
            sequences: Vec::new(),
            extensions: Vec::new(),
            coverage,
        }
    }

    pub fn table(&self, name: &QualifiedName) -> Option<&TableDefinition> {
        self.tables.iter().find(|table| table.name == *name)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TableDefinition {
    pub name: QualifiedName,
    /// In column order.
    pub columns: Vec<ColumnDefinition>,
    pub primary_key: Option<PrimaryKey>,
    pub foreign_keys: Vec<ForeignKeyDefinition>,
    pub unique_constraints: Vec<UniqueConstraint>,
    pub check_constraints: Vec<CheckConstraint>,
    /// Indexes that do not belong to a primary key or unique constraint.
    pub indexes: Vec<IndexDefinition>,
}

impl TableDefinition {
    pub fn new(name: QualifiedName) -> Self {
        Self {
            name,
            columns: Vec::new(),
            primary_key: None,
            foreign_keys: Vec::new(),
            unique_constraints: Vec::new(),
            check_constraints: Vec::new(),
            indexes: Vec::new(),
        }
    }

    pub fn column(&self, name: &str) -> Option<&ColumnDefinition> {
        self.columns.iter().find(|column| column.name == name)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ColumnDefinition {
    pub name: String,
    /// As `format_type` prints it, such as `integer`,
    /// `character varying(255)` or `timestamp with time zone`.
    pub data_type: String,
    pub nullable: bool,
    pub default: Option<ColumnDefault>,
    pub identity: Option<Identity>,
    pub generated: Option<GeneratedColumn>,
}

impl ColumnDefinition {
    pub fn new(name: impl Into<String>, data_type: impl Into<String>, nullable: bool) -> Self {
        Self {
            name: name.into(),
            data_type: data_type.into(),
            nullable,
            default: None,
            identity: None,
            generated: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ColumnDefault {
    /// The default expression, as `pg_get_expr` prints it.
    Sql(String),
    /// The column has a default whose expression was not declared
    /// (`#[column(default)]`). It matches any default.
    Unspecified,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Identity {
    Always,
    ByDefault,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GeneratedColumn {
    pub expression: String,
    /// `STORED`; otherwise `VIRTUAL` (PostgreSQL 18 and later).
    pub stored: bool,
}

/// A constraint name is `None` when it was not declared; PostgreSQL then
/// chooses one, and comparisons ignore it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PrimaryKey {
    pub name: Option<String>,
    pub columns: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ForeignKeyDefinition {
    pub name: Option<String>,
    pub columns: Vec<String>,
    pub references: QualifiedName,
    pub referenced_columns: Vec<String>,
    pub on_delete: ReferentialAction,
    pub on_update: ReferentialAction,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReferentialAction {
    NoAction,
    Restrict,
    Cascade,
    SetNull,
    SetDefault,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UniqueConstraint {
    pub name: Option<String>,
    pub columns: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckConstraint {
    pub name: Option<String>,
    /// As `pg_get_expr` prints it, such as `(price > 0)`.
    pub expression: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IndexDefinition {
    pub name: String,
    pub keys: Vec<IndexKey>,
    pub unique: bool,
    /// The access method, such as `btree` or `gin`.
    pub method: String,
    /// The `WHERE` of a partial index.
    pub predicate: Option<String>,
}

/// One key of an index. Sort order and operator classes are not modeled.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IndexKey {
    Column(String),
    Expression(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EnumDefinition {
    pub name: QualifiedName,
    /// In sort order.
    pub labels: Vec<String>,
}

/// A sequence that is not owned by a column. Sequences of `serial` and
/// identity columns belong to their columns and are not listed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SequenceDefinition {
    pub name: QualifiedName,
    pub data_type: String,
    pub start: i64,
    pub increment: i64,
    pub min: i64,
    pub max: i64,
    pub cycle: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExtensionDefinition {
    pub name: String,
    /// The schema the extension's objects are installed in.
    pub schema: String,
}
