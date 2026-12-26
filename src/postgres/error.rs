use std::error::Error;
use std::fmt;

/// A query whose structure cannot be expressed as valid PostgreSQL SQL.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum CompileError {
    /// A JOIN was added to a query without a FROM table to join to.
    JoinWithoutFrom,
    /// `SELECT *` was used without a FROM table, which PostgreSQL rejects.
    WildcardWithoutFrom,
    /// An INSERT was given an empty list of rows.
    EmptyInsert,
    /// A row of a multi-row INSERT does not assign the same columns, in the
    /// same order, as the first row.
    InconsistentInsertRow { row: usize },
    /// `of`, `nowait` or `skip_locked` was used before any locking clause
    /// (`for_update`, `for_share`, ...) it could modify.
    LockModifierWithoutLock,
    /// A locking clause was given both `NOWAIT` and `SKIP LOCKED`.
    ConflictingLockWait,
    /// A locking clause was added to a `UNION`, `INTERSECT` or `EXCEPT`,
    /// which PostgreSQL does not allow.
    LockingWithSetOperation,
    /// The `ORDER BY` of a `UNION`, `INTERSECT` or `EXCEPT` names an
    /// expression that is not an item of the first query's projection.
    /// PostgreSQL can only sort the combined rows by their output columns.
    SetOperationOrderNotProjected,
    /// `for_keys` was used on a `UNION`, `INTERSECT` or `EXCEPT`. The key
    /// column would be added to the first query only.
    KeysWithSetOperation,
}

impl fmt::Display for CompileError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::JoinWithoutFrom => formatter.write_str("JOIN requires a FROM table"),
            Self::WildcardWithoutFrom => formatter.write_str("SELECT * requires a FROM table"),
            Self::EmptyInsert => formatter.write_str("INSERT requires at least one row"),
            Self::InconsistentInsertRow { row } => write!(
                formatter,
                "INSERT row {row} assigns different columns than the first row"
            ),
            Self::LockModifierWithoutLock => formatter.write_str(
                "OF, NOWAIT and SKIP LOCKED require a FOR UPDATE, FOR NO KEY UPDATE, \
                 FOR SHARE or FOR KEY SHARE clause",
            ),
            Self::ConflictingLockWait => {
                formatter.write_str("a locking clause cannot have both NOWAIT and SKIP LOCKED")
            }
            Self::LockingWithSetOperation => formatter
                .write_str("locking clauses are not allowed with UNION, INTERSECT or EXCEPT"),
            Self::SetOperationOrderNotProjected => formatter.write_str(
                "ORDER BY of UNION, INTERSECT or EXCEPT must name an item of the projection",
            ),
            Self::KeysWithSetOperation => {
                formatter.write_str("for_keys cannot be used on UNION, INTERSECT or EXCEPT")
            }
        }
    }
}

impl Error for CompileError {}
