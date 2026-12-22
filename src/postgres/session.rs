//! Rendering of session statements: `LISTEN`, `UNLISTEN`, `NOTIFY` and
//! advisory locks.

use crate::schema::Identifier;
use crate::value::Value;

use super::CompiledQuery;
use super::compiler::push_identifier;

pub(crate) const UNLISTEN_ALL: &str = "UNLISTEN *";
pub(crate) const ADVISORY_UNLOCK_ALL: &str = "SELECT pg_advisory_unlock_all()";

/// `LISTEN "channel"`. Channel names are identifiers, so they are quoted,
/// never bound.
pub(crate) fn listen(channel: &Identifier) -> String {
    let mut sql = "LISTEN ".to_owned();
    push_identifier(&mut sql, channel);
    sql
}

pub(crate) fn unlisten(channel: &Identifier) -> String {
    let mut sql = "UNLISTEN ".to_owned();
    push_identifier(&mut sql, channel);
    sql
}

/// `SELECT pg_notify($1, $2)`: `NOTIFY` itself takes no parameters, the
/// function does.
pub(crate) fn notify(channel: &str, payload: &str) -> CompiledQuery {
    CompiledQuery {
        sql: "SELECT pg_notify($1, $2)".to_owned(),
        parameters: vec![
            Value::Text(channel.to_owned()),
            Value::Text(payload.to_owned()),
        ],
    }
}

/// An advisory lock function called with one `bigint` key, such as
/// `pg_advisory_lock` or `pg_try_advisory_xact_lock`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AdvisoryLock {
    Lock,
    TryLock,
    Unlock,
    XactLock,
    TryXactLock,
}

pub(crate) fn advisory_lock(function: AdvisoryLock, key: i64) -> CompiledQuery {
    let name = match function {
        AdvisoryLock::Lock => "pg_advisory_lock",
        AdvisoryLock::TryLock => "pg_try_advisory_lock",
        AdvisoryLock::Unlock => "pg_advisory_unlock",
        AdvisoryLock::XactLock => "pg_advisory_xact_lock",
        AdvisoryLock::TryXactLock => "pg_try_advisory_xact_lock",
    };
    CompiledQuery {
        sql: format!("SELECT {name}($1)"),
        parameters: vec![Value::Int8(key)],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn channels_are_quoted_identifiers() {
        assert_eq!(listen(&Identifier::new("jobs")), "LISTEN \"jobs\"");
        assert_eq!(unlisten(&Identifier::new("a\"b")), "UNLISTEN \"a\"\"b\"");
    }

    #[test]
    fn notify_and_advisory_locks_bind_their_arguments() {
        assert_eq!(
            notify("jobs", "1").parameters,
            vec![Value::Text("jobs".to_owned()), Value::Text("1".to_owned())]
        );
        let lock = advisory_lock(AdvisoryLock::TryXactLock, -5);
        assert_eq!(lock.sql, "SELECT pg_try_advisory_xact_lock($1)");
        assert_eq!(lock.parameters, vec![Value::Int8(-5)]);
    }
}
