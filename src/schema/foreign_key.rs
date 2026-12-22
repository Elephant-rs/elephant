use super::Identifier;

/// A reference from a column to a column of another (or the same) table.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ForeignKey {
    schema: Option<Identifier>,
    table: Identifier,
    column: Identifier,
}

impl ForeignKey {
    pub fn new(
        schema: Option<impl Into<String>>,
        table: impl Into<String>,
        column: impl Into<String>,
    ) -> Self {
        Self {
            schema: schema.map(Identifier::new),
            table: Identifier::new(table),
            column: Identifier::new(column),
        }
    }

    pub const fn new_static(
        schema: Option<&'static str>,
        table: &'static str,
        column: &'static str,
    ) -> Self {
        Self {
            schema: match schema {
                Some(schema) => Some(Identifier::from_static(schema)),
                None => None,
            },
            table: Identifier::from_static(table),
            column: Identifier::from_static(column),
        }
    }

    pub fn schema(&self) -> Option<&Identifier> {
        self.schema.as_ref()
    }

    pub fn table(&self) -> &Identifier {
        &self.table
    }

    pub fn column(&self) -> &Identifier {
        &self.column
    }
}
