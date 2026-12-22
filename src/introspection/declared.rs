//! The schema model of tables declared with `#[derive(Table)]`.

use super::model::{
    ColumnDefault, ColumnDefinition, Coverage, DatabaseSchema, ForeignKeyDefinition, Identity,
    PrimaryKey, QualifiedName, ReferentialAction, TableDefinition, UniqueConstraint,
};
use crate::schema::{ColumnSchema, Identifier, SqlType, TableSchema};

/// The schema PostgreSQL uses for a table declared without one: the first
/// entry of the default `search_path`.
pub const DEFAULT_SCHEMA: &str = "public";

impl DatabaseSchema {
    /// A model of the given tables, sorted by name, with
    /// [`Coverage::PARTIAL`]: a diff towards it adds what it declares and
    /// never drops what it does not mention, other than columns and primary
    /// keys of its tables.
    pub fn declared(tables: impl IntoIterator<Item = TableDefinition>) -> Self {
        let mut tables: Vec<TableDefinition> = tables.into_iter().collect();
        tables.sort_by(|left, right| left.name.cmp(&right.name));
        Self {
            tables,
            ..Self::empty(Coverage::PARTIAL)
        }
    }
}

impl TableDefinition {
    /// The table `T` declares, as the schema model describes it.
    ///
    /// Constraint names are left to PostgreSQL. A `#[column(default)]`
    /// without SQL is [`ColumnDefault::Unspecified`]. Foreign keys have no
    /// referential actions.
    pub fn declared<T: TableSchema>() -> Self {
        let table = T::table();
        let schema = table.schema().map_or(DEFAULT_SCHEMA, Identifier::as_str);
        let mut definition =
            TableDefinition::new(QualifiedName::new(schema, table.name().as_str()));
        let columns = T::columns();
        definition.columns = columns.iter().map(column).collect();

        let key: Vec<String> = columns
            .iter()
            .filter(|column| column.is_primary_key())
            .map(|column| column.name().as_str().to_owned())
            .collect();
        if !key.is_empty() {
            definition.primary_key = Some(PrimaryKey {
                name: None,
                columns: key,
            });
        }
        definition.unique_constraints = columns
            .iter()
            .filter(|column| column.is_unique())
            .map(|column| UniqueConstraint {
                name: None,
                columns: vec![column.name().as_str().to_owned()],
            })
            .collect();
        definition.foreign_keys = columns
            .iter()
            .filter_map(|column| {
                let reference = column.foreign_key()?;
                let schema = reference
                    .schema()
                    .map_or(DEFAULT_SCHEMA, Identifier::as_str);
                Some(ForeignKeyDefinition {
                    name: None,
                    columns: vec![column.name().as_str().to_owned()],
                    references: QualifiedName::new(schema, reference.table().as_str()),
                    referenced_columns: vec![reference.column().as_str().to_owned()],
                    on_delete: ReferentialAction::NoAction,
                    on_update: ReferentialAction::NoAction,
                })
            })
            .collect();
        definition
    }
}

fn column(column: &ColumnSchema) -> ColumnDefinition {
    let mut definition = ColumnDefinition::new(
        column.name().as_str(),
        type_name(column.sql_type()),
        column.is_nullable(),
    );
    if column.is_identity() {
        definition.identity = Some(Identity::ByDefault);
    } else if let Some(sql) = column.default_sql() {
        definition.default = Some(ColumnDefault::Sql(sql.to_owned()));
    } else if column.has_default() {
        definition.default = Some(ColumnDefault::Unspecified);
    }
    definition
}

/// The type as `format_type` prints it, so declared and introspected
/// columns compare equal.
pub(crate) fn type_name(sql_type: SqlType) -> String {
    match sql_type {
        SqlType::Time => "time without time zone".to_owned(),
        SqlType::Timestamp => "timestamp without time zone".to_owned(),
        SqlType::TimestampTz => "timestamp with time zone".to_owned(),
        SqlType::Array(element) => format!("{}[]", type_name(*element)),
        SqlType::Enum(name) => enum_type_name(name),
        other => other.name().into_owned(),
    }
}

/// `format_type` quotes a type name only when it needs quoting.
fn enum_type_name(name: &str) -> String {
    let plain = name.starts_with(|first: char| first.is_ascii_lowercase() || first == '_')
        && name.chars().all(|character| {
            character.is_ascii_lowercase() || character.is_ascii_digit() || character == '_'
        });
    if plain {
        name.to_owned()
    } else {
        super::ddl::quote(name)
    }
}
