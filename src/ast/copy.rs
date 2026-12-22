use crate::schema::{Identifier, Table};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CopyDirection {
    /// `FROM STDIN`: the client sends the rows.
    FromStdin,
    /// `TO STDOUT`: the server sends the rows.
    ToStdout,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CopyFormat {
    Text,
    Csv,
}

/// `COPY table (columns) FROM STDIN | TO STDOUT (FORMAT ..., HEADER ...)`.
/// `columns` empty means every column.
#[derive(Clone, Debug, PartialEq)]
pub struct CopyAst {
    pub(crate) table: Table,
    pub(crate) columns: Vec<Identifier>,
    pub(crate) direction: CopyDirection,
    pub(crate) format: CopyFormat,
    pub(crate) header: bool,
}
