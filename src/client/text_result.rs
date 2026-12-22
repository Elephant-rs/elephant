use crate::decode::{DecodeError, Row};

/// The rows of [`Connection::query_text`](super::Connection::query_text):
/// every value as PostgreSQL's text output, or `None` for NULL.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextResult {
    columns: Vec<String>,
    rows: Vec<Vec<Option<String>>>,
    command_tag: String,
    truncated: bool,
}

impl TextResult {
    pub(crate) fn new(
        rows: Vec<Row>,
        command_tag: String,
        truncated: bool,
    ) -> Result<Self, DecodeError> {
        let columns: Vec<String> = rows
            .first()
            .map(|row| row.column_names().map(str::to_owned).collect())
            .unwrap_or_default();
        let rows = rows
            .into_iter()
            .map(|row| row.text_values())
            .collect::<Result<_, _>>()?;
        Ok(Self {
            columns,
            rows,
            command_tag,
            truncated,
        })
    }

    /// The column names. Empty when the statement returned no rows.
    pub fn columns(&self) -> &[String] {
        &self.columns
    }

    pub fn rows(&self) -> &[Vec<Option<String>>] {
        &self.rows
    }

    /// The command tag, such as `SELECT 3` or `INSERT 0 1`. Empty when the
    /// result was truncated.
    pub fn command_tag(&self) -> &str {
        &self.command_tag
    }

    /// Whether the statement had more rows than the limit.
    pub fn is_truncated(&self) -> bool {
        self.truncated
    }
}
