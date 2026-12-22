/// A PostgreSQL transaction isolation level.
///
/// `READ UNCOMMITTED` is not offered: PostgreSQL runs it as `READ COMMITTED`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IsolationLevel {
    ReadCommitted,
    RepeatableRead,
    Serializable,
}

/// The modes a transaction starts with. The defaults are PostgreSQL's
/// session defaults: usually `READ COMMITTED`, `READ WRITE`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TransactionOptions {
    pub(crate) isolation: Option<IsolationLevel>,
    pub(crate) read_only: bool,
    pub(crate) deferrable: bool,
}

impl TransactionOptions {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn isolation(mut self, level: IsolationLevel) -> Self {
        self.isolation = Some(level);
        self
    }

    /// `READ ONLY`: the transaction cannot write to tables.
    pub fn read_only(mut self) -> Self {
        self.read_only = true;
        self
    }

    /// `DEFERRABLE`. PostgreSQL only honors it for `SERIALIZABLE READ ONLY`
    /// transactions, which then wait for a snapshot that cannot fail with a
    /// serialization error.
    pub fn deferrable(mut self) -> Self {
        self.deferrable = true;
        self
    }
}
