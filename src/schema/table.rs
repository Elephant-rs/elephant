use super::Identifier;
use super::column::Column;

/// A PostgreSQL table, optionally qualified by a schema and optionally aliased.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Table {
    pub(crate) schema: Option<Identifier>,
    pub(crate) name: Identifier,
    pub(crate) alias: Option<Identifier>,
}

impl Table {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            schema: None,
            name: Identifier::new(name),
            alias: None,
        }
    }

    /// A table whose name is known at compile time, usable in constants.
    pub const fn new_static(name: &'static str) -> Self {
        Self {
            schema: None,
            name: Identifier::from_static(name),
            alias: None,
        }
    }

    pub const fn with_schema_static(schema: &'static str, name: &'static str) -> Self {
        Self {
            schema: Some(Identifier::from_static(schema)),
            name: Identifier::from_static(name),
            alias: None,
        }
    }

    pub fn with_schema(schema: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            schema: Some(Identifier::new(schema)),
            name: Identifier::new(name),
            alias: None,
        }
    }

    /// Returns this table under an alias, as in `FROM "users" AS "u"`.
    ///
    /// Columns created from the aliased table are qualified by the alias.
    pub fn alias(&self, alias: impl Into<String>) -> Self {
        Self {
            schema: self.schema.clone(),
            name: self.name.clone(),
            alias: Some(Identifier::new(alias)),
        }
    }

    pub fn name(&self) -> &Identifier {
        &self.name
    }

    pub fn schema(&self) -> Option<&Identifier> {
        self.schema.as_ref()
    }

    pub fn column<T>(&self, name: impl Into<String>) -> Column<T> {
        Column::new(self.clone(), name)
    }
}
