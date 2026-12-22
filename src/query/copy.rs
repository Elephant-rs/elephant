use crate::ast::{CopyAst, CopyDirection, CopyFormat};
use crate::postgres::{CompileError, CompiledQuery, PostgresCompiler};
use crate::schema::Table;

use super::IntoColumnList;
use super::column_list::column_names;

/// `COPY table [(columns)] FROM STDIN | TO STDOUT`, in text format unless
/// `csv` is called. Run it with `Connection::copy_in` or
/// `Connection::copy_out`, which stream the data.
///
/// ```
/// use elephant::{Elephant, Table};
/// let users = Table::new("users");
/// let id = users.column::<i32>("id");
/// let email = users.column::<String>("email");
/// let copy = Elephant::new().copy_from_stdin(users).columns((&id, &email)).csv();
/// assert_eq!(
///     copy.to_sql().unwrap().sql,
///     "COPY \"users\" (\"id\", \"email\") FROM STDIN (FORMAT csv)"
/// );
/// ```
#[derive(Clone, Debug)]
pub struct CopyQuery {
    ast: CopyAst,
}

impl CopyQuery {
    pub(crate) fn new(table: Table, direction: CopyDirection) -> Self {
        Self {
            ast: CopyAst {
                table,
                columns: Vec::new(),
                direction,
                format: CopyFormat::Text,
                header: false,
            },
        }
    }

    /// Copies only these columns, in this order.
    pub fn columns<L: IntoColumnList>(mut self, columns: L) -> Self {
        self.ast.columns = column_names(columns);
        self
    }

    /// `FORMAT csv`.
    pub fn csv(mut self) -> Self {
        self.ast.format = CopyFormat::Csv;
        self
    }

    /// `HEADER true`: the first line names the columns. `COPY FROM`
    /// skips it.
    pub fn header(mut self) -> Self {
        self.ast.header = true;
        self
    }

    /// Compiles the statement without a database connection. `COPY` takes
    /// no parameters.
    pub fn to_sql(&self) -> Result<CompiledQuery, CompileError> {
        PostgresCompiler::new().compile_copy(&self.ast)
    }
}
