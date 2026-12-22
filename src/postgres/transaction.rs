//! Rendering of PostgreSQL transaction control statements.

use crate::schema::Identifier;
use crate::transaction::{IsolationLevel, TransactionOptions};

use super::compiler::push_identifier;

pub(crate) const COMMIT: &str = "COMMIT";
pub(crate) const ROLLBACK: &str = "ROLLBACK";

pub(crate) fn begin(options: &TransactionOptions) -> String {
    let mut modes = Vec::new();
    if let Some(level) = options.isolation {
        modes.push(match level {
            IsolationLevel::ReadCommitted => "ISOLATION LEVEL READ COMMITTED",
            IsolationLevel::RepeatableRead => "ISOLATION LEVEL REPEATABLE READ",
            IsolationLevel::Serializable => "ISOLATION LEVEL SERIALIZABLE",
        });
    }
    if options.read_only {
        modes.push("READ ONLY");
    }
    if options.deferrable {
        modes.push("DEFERRABLE");
    }

    if modes.is_empty() {
        "BEGIN".to_owned()
    } else {
        format!("BEGIN {}", modes.join(", "))
    }
}

pub(crate) fn savepoint(name: &Identifier) -> String {
    statement("SAVEPOINT ", name)
}

pub(crate) fn release_savepoint(name: &Identifier) -> String {
    statement("RELEASE SAVEPOINT ", name)
}

pub(crate) fn rollback_to_savepoint(name: &Identifier) -> String {
    statement("ROLLBACK TO SAVEPOINT ", name)
}

fn statement(command: &str, name: &Identifier) -> String {
    let mut sql = command.to_owned();
    push_identifier(&mut sql, name);
    sql
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn begin_renders_each_mode() {
        assert_eq!(begin(&TransactionOptions::new()), "BEGIN");
        assert_eq!(
            begin(
                &TransactionOptions::new()
                    .isolation(IsolationLevel::Serializable)
                    .read_only()
                    .deferrable()
            ),
            "BEGIN ISOLATION LEVEL SERIALIZABLE, READ ONLY, DEFERRABLE"
        );
        assert_eq!(
            begin(&TransactionOptions::new().isolation(IsolationLevel::RepeatableRead)),
            "BEGIN ISOLATION LEVEL REPEATABLE READ"
        );
        assert_eq!(
            begin(&TransactionOptions::new().isolation(IsolationLevel::ReadCommitted)),
            "BEGIN ISOLATION LEVEL READ COMMITTED"
        );
    }

    #[test]
    fn savepoint_names_are_quoted_identifiers() {
        let name = Identifier::new("elephant_savepoint_2");
        assert_eq!(savepoint(&name), "SAVEPOINT \"elephant_savepoint_2\"");
        assert_eq!(
            release_savepoint(&name),
            "RELEASE SAVEPOINT \"elephant_savepoint_2\""
        );
        assert_eq!(
            rollback_to_savepoint(&name),
            "ROLLBACK TO SAVEPOINT \"elephant_savepoint_2\""
        );
    }
}
