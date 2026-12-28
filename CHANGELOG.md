# Changelog

All notable changes to Elephant are documented in this file.

## [0.3.2]

### Changed

- Elephant supports PostgreSQL 18 and newer. `MINIMUM_SERVER_VERSION` is now 18, so introspection and the CLI commands that use it refuse older servers; the README and guide previously said 15.

## [0.3.1]

### Added

- `Migrator::lock_timeout(duration)`: a run gives up with
  `MigrationError::LockTimeout` when another run holds the migration lock
  for longer.

### Fixed

- Concurrent migration runs no longer deadlock (`40P01`) when a migration
  runs `CREATE INDEX CONCURRENTLY`: a waiting run retries
  `pg_try_advisory_lock` every 100 ms instead of blocking in
  `pg_advisory_lock`, which the index build waited for.
- `serde_json::Value` decodes `json` columns and `json[]` elements, not
  only `jsonb`, as documented.
- Dropping a stream inside a transaction no longer aborts the transaction.
  There a stream asks for its rows in batches of 1000, so stopping early
  reads at most the rest of a batch instead of cancelling the statement.
- A cached statement that fails because a schema change altered its
  result columns (`0A000`) or because it was deallocated (`26000`) is
  prepared and run again once when no transaction is open, so requests no
  longer fail once per connection after a migration. Inside a transaction
  the error is still returned, as the transaction is aborted.
- Decoding a projection into a type that does not match it, such as a
  tuple projection read as a struct, reports
  ``rows of a projection of `(..)` cannot be decoded as `T` `` first,
  instead of an unexplained `Decode` bound.

### Documentation

- `.all_as`, `.one_as` and `.optional_as` with a turbofish take the
  executor too: the README and the guide now show `.all_as::<T, _>(&db)`,
  which compiles, instead of `.all_as::<T>(&db)`.
- The guide explains the statement cache after schema changes, the
  migration lock and the compile errors as the compiler prints them.

## [0.3.0]

### Added

- `#[derive(PgNewtype)]`: a tuple struct with one field, such as
  `struct UserId(i64)`, becomes a column, parameter and result type stored
  as its field's PostgreSQL type. Columns of a newtype accept only that
  newtype, and it also reads `DOMAIN` columns over the field type.
- `.stream()` and `.stream_as::<T>()` on every query that returns rows:
  a `RowStream` reads and decodes rows one at a time, so large results are
  never held in memory. Dropping a stream early is safe.
- `.for_keys(&column, keys)` on SELECT, run with `.all()` / `.all_as()`:
  the related rows of many parents in one query (`column = ANY ($1)`),
  grouped by key in a `RowsByKey`, so loading related rows needs no
  query per parent (N+1).
- `#[derive(PgNewtype)]` types are array elements when their field type
  is, so `Vec<UserId>` binds as a PostgreSQL array (`eq_any`, `for_keys`).

## [0.2.0]

### Added

- `#[elephant::main]` and `#[elephant::test]`: start the Tokio runtime for
  a program or a test, so `cargo add elephant` is the only dependency an
  application needs. They are in the new `runtime` feature, on by default;
  applications that already use `#[tokio::main]` can keep it and turn the
  feature off.

## [0.1.0]

### Added

- The `elephant` executable, behind the `cli` feature (off by default;
  `cargo install elephant --features cli`):
  - `migrate` (run, `status`, `new`, `revert`, `generate`);
  - `schema pull` and `schema diff`;
  - the Elephant Console: SQL and inspection commands, Ctrl-C
    cancellation, and row-limited results.
- `Connection::query_text` and `TextResult`: ad hoc SQL with text
  results and a row limit.
- `migration::split_statements`.
- `DatabaseSchema::to_json` and `from_json`.
- `Display` for `ConnectOptions`, without the password.
- The guide (`elephant::guide` on docs.rs, `docs/guide/` in the repository):
  getting started, schema, select, mutations, execution, types,
  connections, errors, migrations and an AI reference, with every example
  compiled as a doctest.
- `elephant-macros` is published on crates.io with `elephant`, at the same
  version. Users never add it: the `derive` feature brings it in.

### Changed

- The minimum supported Rust version is 1.89 (`rust-version`).

## [0.0.10]

### Added

- `introspection` feature:
  - a schema model (tables, columns, primary, foreign, unique and check
    constraints, indexes, enums, sequences, extensions) read from
    `pg_catalog` with `introspect`, or declared with
    `TableDefinition::declared::<T>()`;
  - `diff` between two models, with destructive changes marked;
  - PostgreSQL DDL for each change.
- `migrate` feature:
  - versioned SQL migrations (`Migrations`, `Migrator`): run, revert,
    status, a control table with checksums, an advisory lock, and a
    `-- elephant:no-transaction` marker;
  - `embed_migrations!`;
  - `draft` and `write_draft` to generate a migration from a diff.
- `#[column(identity)]`, `#[column(unique)]` and
  `#[column(default = "sql")]`.

## [0.0.9]

### Added

- Optional types: `uuid`, `chrono` (date, time, timestamp, timestamptz),
  `rust_decimal` (numeric) and `serde_json` (json, jsonb, `Json<T>`)
  features; `Interval`; one-dimensional arrays as `Vec<T>`.
- `#[derive(PgEnum)]` for PostgreSQL enums.
- `sum(bigint)` and integer `avg` as `Decimal`.
- Expressions: `case_when`, `coalesce`, `nullif`, `greatest`, `least`, `!`,
  `between`, `exists`, scalar subqueries, `eq_any`/`ne_all`,
  `is_distinct_from`, typed arithmetic, `concat`, typed `cast`, `lower`,
  `upper`, `length`, `trim`, `now`, `current_date`.
- Composition: `Cte` (with `WITH RECURSIVE` and mutation CTEs), `union`,
  `union_all`, `intersect`, `except`, derived tables, `LATERAL`,
  `cross_join` and `JOIN ... USING`.
- Aggregation: `Aggregate` with `filter` and `over`, `Window`, window
  functions, `count_all`, `string_agg`, `array_agg`, `bool_and`, `bool_or`,
  `NULLS FIRST`/`NULLS LAST`.
- JSONB operators (`->`, `->>`, `#>`, `#>>`, `@>`, `<@`, `?`, `?|`, `?&`),
  `jsonb_build_object` and `jsonb_agg`.
- Row locking: `for_update`, `for_no_key_update`, `for_share`,
  `for_key_share`, `of`, `nowait`, `skip_locked`.
- `COPY FROM STDIN`/`TO STDOUT` streaming (`CopyQuery`, `CopyIn`, `CopyOut`),
  `LISTEN`/`NOTIFY` (`Notification`) and advisory locks.

### Changed

- `count`, `sum`, `avg`, `min` and `max` return `Aggregate<T>`.
- `from` and joins accept tables, CTEs and derived tables.
- A connection returned to the pool is cleaned up (rollback, unlock,
  unlisten) before it becomes idle, instead of on its next use.

## [0.0.8]

### Added

- Optional `tls` feature (rustls): `sslmode` disable, prefer (default),
  require, verify-ca and verify-full; `sslrootcert`, `sslcert`, `sslkey`.
- SCRAM-SHA-256-PLUS with `channel_binding` disable, prefer and require.
- Per-connection prepared statement cache (`statement_cache_capacity`).
- Declared parameter types and binary format for known types.
- `CancelToken`, recovery of abandoned operations, `connect_timeout`,
  client-side `statement_timeout`, session parameters and URL `options`.
- Optional `tracing` feature with acquire, query, decode and protocol spans
  and notice events; parameter values are never recorded.
- `scripts/test-postgres.sh start --tls`.

### Changed

- `Value::Int` and `Value::Float` became `Int2`, `Int4`, `Int8`, `Float4`
  and `Float8`.
- A dropped execution future no longer breaks the connection when the
  request was fully sent.

## [0.0.7]

### Added

- `elephant-macros` and `#[derive(Table)]`, re-exported by `elephant` behind
  the default `derive` feature. It generates `User::column` constants,
  `User::table()`, `TableSchema`, `FromRow` and `Insertable`.
- Attributes `#[table(name, schema)]` and
  `#[column(name, primary_key, default, references, skip)]`.
- PostgreSQL type metadata: `PostgresType` and `SqlType`; column metadata
  through `Column::schema()` and `ColumnSchema`; `ForeignKey`.
- Constant tables and columns: `Identifier::from_static`,
  `Table::new_static`, `Table::with_schema_static`, `Column::new_static`,
  and the `const` modifiers `primary_key`, `with_default` and `references`.
- `InsertInto::value` and `values_from` for `Insertable` values.

### Removed

- `ColumnValue` for `i8` and `isize`, which have no PostgreSQL column type.

## [0.0.6]

### Added

- `INSERT`: single row, several rows (`values_many`), `DEFAULT VALUES` and
  `INSERT ... SELECT` with typed target columns.
- `UPDATE ... SET`, `UPDATE ... FROM`, `DELETE` and `DELETE ... USING`, which
  must choose `where_` or `all_rows` before they compile or run.
- Typed `RETURNING` and `returning_all` on all mutations, executed with
  `all`, `one` and `optional`; `execute` on every mutation.
- `ON CONFLICT DO NOTHING` (with or without target), `DO UPDATE`,
  `DO UPDATE ... WHERE`, `ON CONSTRAINT`, and typed `excluded(column)`.
- Typed assignments (`column.set(..)`), nullable columns (`Column<Option<T>>`)
  with `set(None)`, comparisons between nullable and plain columns, and
  `like`/`ilike` on nullable text.
- `CompileError::EmptyInsert` and `CompileError::InconsistentInsertRow`.

## [0.0.5]

### Added

- Typed execution: `all`, `one`, `optional` on `SelectQuery` return the
  projection's Rust type; `all_as`, `one_as`, `optional_as` decode into the
  same shape with any item made `Option` (`FromProjection`).
- `FromRow` for mapping rows into structs, implemented for `Row`, decodable
  types and tuples.
- `RawQuery` execution: `all`, `one`, `optional`, their `_as` forms and
  `execute`.
- `Executor`: the same query runs on `&Database`, `&mut Connection`,
  `&mut PooledConnection`, `&mut Transaction` and `&mut Savepoint`.
- `Database`: a connection pool with minimum and maximum size, fair
  acquisition, acquire and idle timeouts, maximum lifetime, replacement of
  broken connections and graceful `close`.
- Transactions with isolation levels, `READ ONLY` and `DEFERRABLE`; nested
  savepoints; rollback of transactions and savepoints dropped unfinished.
- `PoolError`, `RowCountError`, `TransactionError` and
  `DecodeError::ColumnCount`; `DatabaseError::is_serialization_failure` and
  `is_deadlock`.

### Changed

- SHA-256, HMAC-SHA-256 and MD5 are implemented by Elephant; the `sha2`,
  `hmac` and `md-5` dependencies were removed. Only `tokio` and `getrandom`
  remain.

## [0.0.4]

### Added

- PostgreSQL driver: `Connection` with `connect`, `connect_with`, `query`,
  `execute` and `close`, using the extended query protocol over TCP.
- Elephant's own implementation of the PostgreSQL 3.0 wire protocol.
- Authentication with trust, cleartext password, MD5 and SCRAM-SHA-256,
  including verification of the server's SCRAM signature.
- `ConnectOptions` builder and `postgres://` URI parsing. The password is
  never shown in `Debug` or errors; TLS `sslmode` values other than
  `disable` are refused until TLS is supported.
- `Row` with access by position or name, and decoding of `bool`, `i16`,
  `i32`, `i64`, `f32`, `f64`, `String`, `Vec<u8>` and `Option<T>`.
- Raw SQL escape hatch: `Elephant::raw(sql).bind(value)`.
- Layered errors: `ConnectionError`, `AuthenticationError`, `ProtocolError`,
  `DatabaseError` (with SQLSTATE and all server fields) and `DecodeError`,
  composed by `Error`.
- `Value::Bytes` for `bytea`, and `From` conversions into `Value`.
- `scripts/test-postgres.sh` for an isolated PostgreSQL test instance.

### Changed

- `Value` is now `#[non_exhaustive]`.

## [0.0.3]

### Added

- `Elephant` query-building entry point with `select` and `select_all`; it
  holds no connection and performs no I/O.
- Typed projections: `SelectQuery<O>` carries the Rust shape of a projected
  row, for single items and tuples of up to 12 items.
- Typed `Expression<T>`; predicates are `Expression<bool>`.
- Column-to-column comparisons, rendered as identifiers without bindings.
- `is_null` / `is_not_null`, `like` / `ilike` (textual columns only), `in_`
  (an empty list compiles to `FALSE`) and `in_subquery`.
- `DISTINCT`, PostgreSQL `DISTINCT ON`, table aliases and expression aliases.
- `INNER`, `LEFT`, `RIGHT` and `FULL` joins.
- `GROUP BY`, `HAVING` and the `count`, `sum`, `avg`, `min`, `max` aggregates.
- SELECT subqueries share the outer query's parameter numbering.
- `CompileError` for queries PostgreSQL would reject (JOIN or `SELECT *`
  without FROM).

### Changed

- Queries are compiled with `SelectQuery::to_sql`, which returns
  `Result<CompiledQuery, CompileError>`, replacing `compile`.
- The free functions `select` and `select_all` were replaced by methods on
  `Elephant`.
- `Expression` is now generic over its value type.

## [0.0.2]

### Added

- Tables, schema-qualified tables and typed columns (`Table`, `Column<T>`).
- PostgreSQL identifier quoting with embedded quote escaping (`Identifier`).
- Typed comparisons on columns: `eq`, `ne`, `gt`, `gte`, `lt`, `lte`.
- Logical composition of expressions with `and` and `or`, preserving precedence.
- `SELECT` with explicit projections or `select_all`, `FROM`, `WHERE`,
  `ORDER BY` (`asc` / `desc`, multiple orderings), `LIMIT` and `OFFSET`.
- PostgreSQL compiler producing `CompiledQuery` with deterministic `$N`
  parameter numbering; user values are always bound as parameters.

## [0.0.1]

- Initial crate placeholder.
