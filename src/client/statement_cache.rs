//! The per-connection cache of prepared statements.
//!
//! A statement is keyed by its SQL text and parameter types. When the cache
//! is full, the least recently used statement is evicted and must be closed
//! on the server. A capacity of zero disables the cache: every statement
//! uses the unnamed statement, as connection poolers in transaction mode
//! require.

use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Key {
    sql: String,
    parameter_types: Vec<u32>,
}

#[derive(Debug)]
struct Entry {
    name: String,
    last_used: u64,
}

#[derive(Debug)]
pub(crate) struct StatementCache {
    capacity: usize,
    entries: HashMap<Key, Entry>,
    clock: u64,
    next_name: u64,
}

/// How to run a statement.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Plan {
    /// Already prepared under this name: bind and execute only.
    Prepared(String),
    /// Parse under this name first, then `remember` it once the server
    /// confirms. `evict` is a statement to close to make room.
    Prepare { name: String, evict: Option<String> },
    /// The cache is disabled: parse into the unnamed statement.
    Unnamed,
}

impl StatementCache {
    pub(crate) fn new(capacity: usize) -> Self {
        Self {
            capacity,
            entries: HashMap::new(),
            clock: 0,
            next_name: 0,
        }
    }

    pub(crate) fn plan(&mut self, sql: &str, parameter_types: &[u32]) -> Plan {
        if self.capacity == 0 {
            return Plan::Unnamed;
        }
        self.clock += 1;
        let key = Key {
            sql: sql.to_owned(),
            parameter_types: parameter_types.to_vec(),
        };
        if let Some(entry) = self.entries.get_mut(&key) {
            entry.last_used = self.clock;
            return Plan::Prepared(entry.name.clone());
        }

        let evict = if self.entries.len() >= self.capacity {
            self.evict_least_recently_used()
        } else {
            None
        };
        self.next_name += 1;
        Plan::Prepare {
            name: format!("elephant_{}", self.next_name),
            evict,
        }
    }

    /// Records a statement the server has prepared.
    pub(crate) fn remember(&mut self, sql: &str, parameter_types: &[u32], name: String) {
        if self.capacity == 0 {
            return;
        }
        self.entries.insert(
            Key {
                sql: sql.to_owned(),
                parameter_types: parameter_types.to_vec(),
            },
            Entry {
                name,
                last_used: self.clock,
            },
        );
    }

    /// Forgets a statement the server can no longer run as prepared,
    /// returning its name.
    pub(crate) fn forget(&mut self, sql: &str, parameter_types: &[u32]) -> Option<String> {
        self.entries
            .remove(&Key {
                sql: sql.to_owned(),
                parameter_types: parameter_types.to_vec(),
            })
            .map(|entry| entry.name)
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.entries.len()
    }

    fn evict_least_recently_used(&mut self) -> Option<String> {
        let key = self
            .entries
            .iter()
            .min_by_key(|(_, entry)| entry.last_used)
            .map(|(key, _)| key.clone())?;
        self.entries.remove(&key).map(|entry| entry.name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prepare(cache: &mut StatementCache, sql: &str) -> Plan {
        let plan = cache.plan(sql, &[23]);
        if let Plan::Prepare { name, .. } = &plan {
            cache.remember(sql, &[23], name.clone());
        }
        plan
    }

    #[test]
    fn repeated_statements_reuse_their_prepared_name() {
        let mut cache = StatementCache::new(10);
        assert_eq!(
            prepare(&mut cache, "SELECT $1"),
            Plan::Prepare {
                name: "elephant_1".to_owned(),
                evict: None
            }
        );
        assert_eq!(
            prepare(&mut cache, "SELECT $1"),
            Plan::Prepared("elephant_1".to_owned())
        );
    }

    #[test]
    fn parameter_types_are_part_of_the_key() {
        let mut cache = StatementCache::new(10);
        prepare(&mut cache, "SELECT $1");
        assert!(matches!(
            cache.plan("SELECT $1", &[20]),
            Plan::Prepare { .. }
        ));
    }

    #[test]
    fn a_full_cache_evicts_the_least_recently_used_statement() {
        let mut cache = StatementCache::new(2);
        prepare(&mut cache, "a");
        prepare(&mut cache, "b");
        prepare(&mut cache, "a");
        assert_eq!(
            prepare(&mut cache, "c"),
            Plan::Prepare {
                name: "elephant_3".to_owned(),
                evict: Some("elephant_2".to_owned())
            }
        );
        assert_eq!(cache.len(), 2);
        assert_eq!(
            prepare(&mut cache, "a"),
            Plan::Prepared("elephant_1".to_owned())
        );
    }

    #[test]
    fn statements_not_confirmed_by_the_server_are_not_cached() {
        let mut cache = StatementCache::new(2);
        assert!(matches!(cache.plan("broken", &[]), Plan::Prepare { .. }));
        assert!(matches!(cache.plan("broken", &[]), Plan::Prepare { .. }));
        assert_eq!(cache.len(), 0);
    }

    #[test]
    fn invalidated_statements_are_forgotten() {
        let mut cache = StatementCache::new(2);
        prepare(&mut cache, "SELECT * FROM t");
        assert_eq!(
            cache.forget("SELECT * FROM t", &[23]),
            Some("elephant_1".to_owned())
        );
        assert!(matches!(
            prepare(&mut cache, "SELECT * FROM t"),
            Plan::Prepare { .. }
        ));
    }

    #[test]
    fn capacity_zero_disables_the_cache() {
        let mut cache = StatementCache::new(0);
        assert_eq!(prepare(&mut cache, "SELECT 1"), Plan::Unnamed);
        assert_eq!(prepare(&mut cache, "SELECT 1"), Plan::Unnamed);
        assert_eq!(cache.len(), 0);
    }
}
