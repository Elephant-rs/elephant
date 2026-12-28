# Elephant Architecture

Elephant is a PostgreSQL-first, type-safe query builder for Rust.

Its primary goal is to provide an idiomatic Rust API for building and executing PostgreSQL queries without hiding SQL or PostgreSQL behind ORM abstractions.

This document defines the architectural boundaries of Elephant.

---

# 1. Documentation Responsibilities

Elephant's documentation is divided into three levels.

## Architecture

`docs/architecture.md`

Defines:

* architectural boundaries
* component responsibilities
* dependency direction
* data flow
* architectural invariants
* product boundaries

This document answers:

> How is Elephant architected?

## Development Guidelines

`docs/development.md`

Defines:

* development practices
* SOLID principles
* code organization
* file responsibilities
* testing standards
* naming
* error handling
* dependency rules
* code quality standards

This document answers:

> How should Elephant code be written?

## Milestones

`docs/milestones/`

Defines:

* current feature scope
* deliverables
* acceptance criteria
* Definition of Done
* implementation sequence

These documents answer:

> What should be implemented now?

The precedence order is:

```text
Architecture
     ↓
Development Guidelines
     ↓
Active Milestone
```

A milestone must not violate architectural constraints or development standards in order to satisfy its acceptance criteria.

If a milestone reveals that an architectural rule must change, the architecture must be explicitly reviewed and updated rather than silently bypassed.

---

# 2. Product Definition

Elephant is:

> A PostgreSQL-first, type-safe query builder for Rust.

Elephant provides a type-safe, SQL-oriented Rust API for constructing and executing PostgreSQL queries while embracing PostgreSQL rather than abstracting it away.

Elephant is not:

> An ORM that happens to support PostgreSQL.

Elephant is also not intended to become a generic database abstraction.

PostgreSQL is part of the product identity.

---

# 3. Core Architectural Principles

Elephant follows these principles:

* PostgreSQL-first
* Query Builder first
* type-safe whenever practical
* SQL-oriented API
* explicit behavior
* predictable SQL generation
* no Active Record
* no database dialect abstraction
* no hidden queries
* no implicit database access
* async-first for I/O
* query construction independent from execution
* minimal runtime overhead
* PostgreSQL capabilities exposed rather than hidden

A developer familiar with PostgreSQL should be able to inspect Elephant code and reasonably predict the SQL that will be generated.

Example:

```rust
db.select((
    User::id,
    User::name,
))
.from(User::table)
.where_(
    User::active
        .eq(true)
        .and(User::age.gte(18))
)
.order_by(User::created_at.desc())
.limit(20)
```

should correspond naturally to PostgreSQL equivalent to:

```sql
SELECT "users"."id", "users"."name"
FROM "users"
WHERE "users"."active" = $1
  AND "users"."age" >= $2
ORDER BY "users"."created_at" DESC
LIMIT 20
```

with bindings:

```text
$1 = true
$2 = 18
```

---

# 4. Architectural Layers

Elephant is organized conceptually into the following layers:

```text
Schema
   │
   ▼
Query Builder
   │
   ▼
AST
   │
   ▼
PostgreSQL Compiler
   │
   ▼
CompiledQuery
   │
   ▼
Executor
   │
   ▼
Client
   │
   ▼
Protocol
   │
   ▼
Transport
   │
   ▼
PostgreSQL
```

The response path follows the opposite direction:

```text
PostgreSQL
    │
    ▼
Transport
    │
    ▼
Protocol
    │
    ▼
Rows
    │
    ▼
Decoder
    │
    ▼
Typed Rust Values
```

Each layer owns a specific responsibility.

| Layer               | Responsibility                                            |
| ------------------- | --------------------------------------------------------- |
| Schema              | Tables, columns, constraints and PostgreSQL type metadata |
| Query Builder       | Public typed API for constructing queries                 |
| AST                 | Internal semantic representation of SQL queries           |
| PostgreSQL Compiler | Converts AST into PostgreSQL SQL and bindings             |
| CompiledQuery       | Boundary between query construction and execution         |
| Executor            | Executes compiled queries                                 |
| Client              | Manages PostgreSQL sessions and query communication       |
| Protocol            | Encodes and decodes PostgreSQL wire protocol messages     |
| Transport           | TCP/TLS communication                                     |
| Decoder             | Converts PostgreSQL values into Rust values               |

These boundaries should remain visible in the implementation.

---

# 5. Dependency Direction

Dependencies flow toward lower-level abstractions.

The primary query path is:

```text
Schema
   ↓
Query Builder
   ↓
AST
   ↓
Compiler
```

The execution path is:

```text
Executor
   ↓
Client
   ↓
Protocol
   ↓
Transport
```

The compiler connects query construction with execution through:

```text
AST
 ↓
Compiler
 ↓
CompiledQuery
 ↓
Executor
```

Dependencies must not arbitrarily flow in both directions.

---

# 6. Forbidden Dependencies

The following dependencies are architecturally forbidden unless this document is explicitly revised.

```text
Schema
    ✗ must not depend on Query Builder

AST
    ✗ must not depend on Query Builder

AST
    ✗ must not depend on Compiler

Compiler
    ✗ must not depend on Executor

Query Builder
    ✗ must not depend on Executor

Query Builder
    ✗ must not depend on Client

Query Builder
    ✗ must not depend on Protocol

Protocol
    ✗ must not depend on Query Builder

Protocol
    ✗ must not depend on AST

Transport
    ✗ must not depend on Query Builder

Transport
    ✗ must not depend on AST
```

For example:

```text
Query Builder → AST
```

is valid.

But:

```text
AST → Query Builder
```

is not.

Likewise:

```text
Compiler → AST
```

is valid.

But:

```text
AST → Compiler
```

is not.

These rules exist to preserve independent reasoning and testing of each layer.

---

# 7. Schema Layer

The Schema layer represents PostgreSQL database structures in Rust.

Its responsibilities include:

* tables
* columns
* PostgreSQL type metadata
* primary keys
* foreign keys
* nullability
* constraints
* generated values
* defaults
* relation metadata

Conceptually:

```text
Table
Column<T>
PrimaryKey<T>
ForeignKey<T>
```

Example:

```rust
User::table
User::id
User::name
User::email
User::active
User::created_at
```

Columns carry compile-time type information.

Conceptually:

```text
users.id          → Column<Uuid>
users.name        → Column<String>
users.active      → Column<bool>
users.created_at  → Column<Timestamp>
```

The Schema layer provides metadata to the Query Builder.

It does not construct complete queries.

It does not compile SQL.

It does not perform I/O.

---

# 8. Type Safety Boundary

Type safety is primarily enforced at Elephant's public API boundary.

The Query Builder and Schema layers should use Rust's type system to prevent invalid operations whenever doing so provides meaningful safety.

For example:

```rust
User::age.eq(18)
```

should compile.

While:

```rust
User::age.eq("eighteen")
```

should fail at compile time.

Likewise, operations should only exist where semantically appropriate.

For example:

```rust
User::name.ilike("%john%")
```

is valid for a compatible textual column.

An equivalent operation on an incompatible numeric column should not be accepted by the typed API.

However, compile-time information should not automatically propagate through every internal layer if doing so creates excessive generic complexity.

The architectural rule is:

> Type safety belongs primarily at the API boundary; the internal AST should prioritize a stable, understandable semantic representation.

The Query Builder may use generics extensively to validate operations and then lower those operations into a simpler internal AST.

Avoid architectures where every AST node becomes deeply parameterized solely to preserve information that has already been validated.

For example, avoid unnecessary internal structures resembling:

```text
SelectQuery<
    Projection<
        Tuple3<
            Column<User, Uuid>,
            Column<User, String>,
            Aggregate<
                Count<
                    Column<Post, Uuid>
                >
            >
        >
    >,
    From<User>,
    ...
>
```

unless such complexity provides a concrete and necessary capability.

Type safety is a product feature.

Generic complexity is not.

---

# 9. Query Builder

The Query Builder is Elephant's primary public interface.

Example:

```rust
db.select((
    User::id,
    User::name,
))
.from(User::table)
.where_(
    User::active
        .eq(true)
        .and(User::age.gte(18))
)
.order_by(User::created_at.desc())
.limit(20)
```

Its responsibilities are:

* provide an ergonomic Rust API
* enforce type constraints
* validate query construction where practical
* transform typed operations into AST nodes
* preserve SQL-oriented semantics

The Query Builder must not:

* perform database I/O
* manage connections
* manage connection pools
* encode PostgreSQL protocol messages
* decode PostgreSQL rows
* directly generate SQL strings

The Query Builder constructs semantic query representations.

It does not execute them.

---

# 10. Query Construction Performs No I/O

Query construction must always remain independent from PostgreSQL.

This:

```rust
let query = db
    .select(...)
    .from(...)
    .where_(...);
```

must not:

* acquire a connection
* open a socket
* communicate with PostgreSQL
* execute SQL
* inspect database state

This architectural property allows queries to be:

* tested without PostgreSQL
* inspected
* compiled independently
* used by tooling
* used by the future Elephant Console

---

# 11. Expression System

Expressions represent SQL semantics.

Examples:

```rust
User::id.eq(id)

User::age.gte(18)

User::name.ilike("%john%")

User::deleted_at.is_null()
```

Expressions must be composable:

```rust
User::active
    .eq(true)
    .and(User::age.gte(18))
```

Conceptually:

```text
AND
├── EQ
│   ├── users.active
│   └── Parameter(true)
└── GTE
    ├── users.age
    └── Parameter(18)
```

Expressions describe semantics.

They do not contain pre-rendered SQL.

---

# 12. AST

The AST is Elephant's internal semantic representation of a query.

Example:

```text
Select
├── Projection
│   ├── users.id
│   └── users.name
├── From
│   └── users
├── Where
│   └── And
│       ├── Eq
│       │   ├── users.active
│       │   └── Parameter(true)
│       └── Gte
│           ├── users.age
│           └── Parameter(18)
├── OrderBy
│   └── users.created_at DESC
└── Limit
    └── 20
```

The AST represents what the query means.

It does not represent how PostgreSQL communicates over the network.

The AST must not know:

* connection state
* connection pools
* sockets
* TLS
* PostgreSQL wire messages
* row decoding
* query execution

---

# 13. AST Is Not the Public API

The AST is an internal representation.

Users should construct queries through Elephant's Query Builder.

The normal direction is:

```text
Public Query API
       ↓
Typed validation
       ↓
AST
```

Users should not need to manually construct internal AST nodes.

This separation allows Elephant to evolve its internal query representation without unnecessarily breaking its public API.

A low-level AST API may exist in the future if there is a concrete use case, but it must be deliberate rather than accidental exposure of internals.

---

# 14. AST Does Not Render SQL

AST nodes must not contain PostgreSQL rendering logic.

Avoid designs conceptually equivalent to:

```rust
expression.to_postgres_sql()
```

when the expression itself is responsible for rendering PostgreSQL.

Instead:

```text
AST
 ↓
PostgreSQL Compiler
 ↓
SQL
```

This preserves separation between semantic representation and SQL rendering.

---

# 15. PostgreSQL Compiler

The PostgreSQL Compiler transforms AST into PostgreSQL SQL.

```text
AST
 │
 ▼
PostgresCompiler
 │
 ▼
CompiledQuery
```

Example output:

```sql
SELECT "users"."id", "users"."name"
FROM "users"
WHERE "users"."active" = $1
  AND "users"."age" >= $2
ORDER BY "users"."created_at" DESC
LIMIT 20
```

Bindings:

```text
$1 = true
$2 = 18
```

The compiler owns PostgreSQL-specific rendering behavior.

Its responsibilities include:

* PostgreSQL syntax
* identifier quoting
* parameter numbering
* aliases
* operators
* expressions
* PostgreSQL-specific query syntax

The compiler must be deterministic.

Given the same AST, it must produce equivalent SQL and binding order.

---

# 16. CompiledQuery

Compilation produces a structure conceptually equivalent to:

```rust
pub struct CompiledQuery {
    pub sql: String,
    pub parameters: Vec<Parameter>,
}
```

`CompiledQuery` is an important architectural boundary.

Before this boundary:

```text
Schema
Query Builder
AST
Compiler
```

are concerned with query description and compilation.

After this boundary:

```text
Executor
Client
Protocol
Transport
```

are concerned with execution and communication.

The execution layer should not need to understand the original Query Builder.

---

# 17. Identifiers, Parameters and Raw SQL

Elephant must distinguish between:

```text
Identifier
Parameter
RawSql
```

These concepts are fundamentally different.

## Identifier

Represents database identifiers such as:

```text
users
email
public
user_id
```

Identifiers require PostgreSQL identifier quoting rules.

## Parameter

Represents data values.

Given:

```rust
User::email.eq("john@example.com")
```

Elephant should generate:

```sql
"users"."email" = $1
```

with:

```text
$1 = "john@example.com"
```

## RawSql

Represents explicitly untyped/raw SQL supplied through an escape hatch.

Raw SQL must never be confused internally with identifiers or values.

---

# 18. Parameter Safety

User values should become PostgreSQL parameters whenever possible.

Elephant should generate:

```sql
WHERE "email" = $1
```

rather than interpolating:

```sql
WHERE "email" = 'john@example.com'
```

Parameter numbering must remain deterministic.

Nested expressions and subqueries must preserve correct binding order.

---

# 19. PostgreSQL-Specific Architecture

Elephant intentionally embraces PostgreSQL.

The architecture must support PostgreSQL-specific features naturally.

Examples include:

```text
RETURNING
ON CONFLICT
DISTINCT ON
ILIKE
ANY
ALL
ARRAY
JSON
JSONB
CTE
WITH RECURSIVE
LATERAL
window functions
FILTER
FOR UPDATE
FOR SHARE
SKIP LOCKED
advisory locks
full-text search
COPY
LISTEN
NOTIFY
```

PostgreSQL-specific features are not architectural leaks.

They are part of Elephant's purpose.

Do not weaken the architecture to accommodate hypothetical support for other databases.

---

# 20. PostgreSQL Extensions

The architecture should allow optional PostgreSQL extensions to integrate without contaminating unrelated core components.

Examples include:

```text
PostGIS
pgvector
```

Extension-specific behavior should remain isolated where practical.

The core should provide appropriate extension points only when concrete requirements emerge.

Do not design a generic plugin system prematurely.

---

# 21. Raw SQL Escape Hatch

Elephant must never prevent developers from using PostgreSQL directly.

The API is:

```rust
db.raw("SELECT * FROM users WHERE id = $1")
    .bind(id)
    .all(&database)
    .await?
```

Raw SQL should remain explicit.

It should continue to support parameter binding.

The existence of raw SQL is intentional:

> Elephant should make common PostgreSQL operations safer and more ergonomic without restricting advanced PostgreSQL usage.

---

# 22. Executor

The Executor receives a `CompiledQuery`.

Conceptually:

```text
CompiledQuery
     │
     ▼
  Executor
```

Its responsibilities include:

* obtaining an appropriate connection
* sending the compiled query
* sending parameter values
* receiving results
* propagating database errors
* coordinating row decoding

The Executor must not reconstruct the original AST.

It should not need to know how the Query Builder produced the query.

Results are either collected (`all`, `one`, `optional`) or streamed (`stream`). A stream sends the statement once and reads the server's `DataRow` messages one at a time, decoding each as it is requested; the client reads one message per step, and the collecting operations are that same loop gathering every row. Outside a transaction no cursor or `Execute` row limit is used: PostgreSQL sends the rows as the statement produces them, and TCP flow control stops it while the application is not reading. A stream holds its session for its whole life (a borrowed `&mut` session, or one pooled connection taken from `&Database`), so the borrow checker prevents interleaving another statement. Dropping a stream mid-result relies on the client's existing recovery: the session stays busy and, on its next use, reads the remaining responses or cancels the statement. Cancelling would abort an enclosing transaction, so inside one a stream uses an `Execute` row limit instead: it asks for 1000 rows at a time (the unnamed portal survives `Sync` in a transaction block) and requests the next batch on `PortalSuspended`. An abandoned batch is drained rather than cancelled, bounded by the batch size and the statement timeout, and a stream abandoned between batches leaves nothing to finish.

---

# 23. Executor Capability

Eventually different execution contexts may need to execute the same compiled queries.

For example:

```text
Database
Transaction
Dedicated Connection
```

The architecture should allow shared execution behavior without duplicating query-building logic.

Do not introduce an execution trait until concrete execution implementations require such abstraction.

---

# 24. PostgreSQL Client

The PostgreSQL Client manages a PostgreSQL session.

Conceptually:

```text
Executor
   │
   ▼
Client
   │
   ▼
Protocol
   │
   ▼
Transport
```

Responsibilities may include:

* startup
* authentication
* session state
* prepared statements
* statement lifecycle
* portals
* query execution
* transaction commands
* `COPY` data streaming
* asynchronous notifications (`LISTEN`/`NOTIFY`)
* session advisory locks
* PostgreSQL responses

The client should not know how high-level queries were constructed.

Statements use the extended query protocol. `COPY`, which cannot take parameters, uses the simple query protocol so that its data phase follows the statement directly; the session SQL it needs (`LISTEN`, `UNLISTEN`, `pg_notify`, advisory lock functions) is rendered in `src/postgres/session.rs`, as transaction commands are in `src/postgres/transaction.rs`. Notifications received while other statements run are queued in the session, in order.

It receives commands or compiled representations appropriate to its layer.

---

# 25. PostgreSQL Protocol

The Protocol layer is responsible for PostgreSQL wire protocol semantics.

Its responsibilities include:

* frontend message encoding
* backend message decoding
* message types
* protocol framing
* authentication messages
* row descriptions
* data rows
* error responses
* ready-for-query state

The Protocol layer must not depend on:

* Query Builder
* Schema
* AST
* application models

It should be testable independently.

---

# 26. Transport

Transport is the lowest communication layer.

Its responsibilities include:

```text
TCP
TLS
byte transport
connection lifecycle at transport level
```

Transport should not understand SQL.

Transport should not understand Query Builder concepts.

Transport should not understand AST nodes.

Protocol semantics belong above the transport layer.

The transport is a single type over two streams: plain TCP, or TLS over TCP when the optional `tls` feature is enabled. Reads go through the transport's own buffer so they are cancel-safe: a read either completes and appends its bytes, or is dropped having appended nothing. This lets the client recover a connection whose operation was abandoned while waiting for the server.

The client conducts the `SSLRequest` exchange, because it is a protocol message; the transport only performs the TLS handshake on request. The protocol layer encodes `SSLRequest` and `CancelRequest` but handles every other message identically over TCP and TLS.

---

# 27. Foundational Dependencies

Elephant may use established Rust infrastructure for concerns that are not part of its product differentiation.

Examples include:

* async runtime
* TCP primitives
* TLS
* cryptography
* UUID
* date/time

Elephant should not reimplement these systems merely to claim zero dependencies.

Elephant does, however, keep its dependency tree deliberately small. A dependency must solve something that cannot reasonably be owned by Elephant. In particular:

* the async runtime (`tokio`, with only the features Elephant uses: `net`, `io-util`, `rt`, `sync` and `time`; `rt` runs the clean-up of connections returned to the pool) is a dependency, because PostgreSQL access from async APIs requires non-blocking I/O and writing a runtime would require extensive platform-specific `unsafe` code. The default `runtime` feature adds `rt-multi-thread` for `#[elephant::main]` and `#[elephant::test]`, so a program starts the runtime without depending on Tokio itself; applications that already use `#[tokio::main]` can turn it off;
* operating-system randomness (`getrandom`) is a dependency, because the standard library does not expose a cryptographically secure generator on every platform;
* the small, fully specified hash functions needed by authentication (SHA-256, HMAC-SHA-256 and MD5) are implemented by Elephant in `src/crypto/`, verified against the official test vectors, instead of pulling several crates for client-side proof computation;
* TLS is never implemented by Elephant. It is the optional `tls` feature, backed by `rustls` and `tokio-rustls` with the `ring` provider (which builds with only a C compiler), `webpki-roots` for the default trusted authorities, and `ring` directly for the SHA-384 and SHA-512 digests of SCRAM channel binding. The core works without it;
* `tracing` is the optional `tracing` feature. Without it, the instrumentation points in `src/observability.rs` compile to nothing.

Optional integrations (TLS, UUID, date/time, decimal, JSON, tracing) are offered as opt-in features, so that the default build stays minimal. Each optional PostgreSQL type is a feature named after its crate: `uuid`, `chrono` (the date/time library: its types map one to one to `date`, `time`, `timestamp` and `timestamptz`, and it builds without default features), `rust_decimal` (`numeric`) and `serde_json` (`json`, `jsonb`). `interval` and one-dimensional arrays are Elephant's own types and need no feature. Schema tooling is also opt-in and adds no crate: `introspection` (schema model, catalog introspection, diff and DDL) and `migrate` (migrations, which enables `introspection`).

However, core Elephant capabilities should remain owned by Elephant where they define the product.

These include:

```text
Query AST
Query Builder
PostgreSQL compiler
Schema type system
```

Long-term, PostgreSQL-specific execution components may also become Elephant-owned.

---

# 28. Connection Pool

Connection pooling belongs below query construction.

Conceptually:

```text
Database
   │
   ▼
Pool
   │
   ├── Connection
   ├── Connection
   ├── Connection
   └── Connection
```

Responsibilities may include:

* connection creation
* acquisition
* release
* minimum connections
* maximum connections
* acquisition timeout
* idle timeout
* connection lifetime
* health checks
* broken connection detection
* graceful shutdown

Query ASTs must not know whether execution uses:

* a pool
* a transaction
* a dedicated connection

An idle pooled connection holds no locks and listens to no channel. A connection returned with unfinished work (an open transaction, session advisory locks, `LISTEN`, an abandoned statement or `COPY`) is cleaned up (`ROLLBACK`, `pg_advisory_unlock_all()`, `UNLISTEN *`, drain) in a background task before it becomes idle; the pool does not count its slot free until then, and discards it if the clean-up fails.

---

# 29. Transactions

Transactions belong to the execution layer.

API:

```rust
let mut tx = database.transaction().await?;

db.insert_into(...)
    .execute(&mut tx)
    .await?;

db.update(...)
    .execute(&mut tx)
    .await?;

tx.commit().await?;
```

The execution context is an explicit argument of every execution operation (`all`, `one`, `optional`, `execute`): `&database`, `&mut connection`, `&mut tx` or `&mut savepoint`. Queries are built the same way for all of them, without I/O, and the operation shows where the statement runs.

Transactions support:

* isolation levels
* read-only transactions
* deferrable transactions
* savepoints

Transactions must not alter Query Builder semantics.

---

# 30. Row Decoding

PostgreSQL responses must be decoded independently from query construction.

Conceptually:

```text
DataRow
   │
   ▼
PostgreSQL Type Information
   │
   ▼
Decoder
   │
   ▼
Rust Values
```

Row decoding is responsible for converting PostgreSQL representations into Rust values.

It should not know how the original query was constructed.

Each optional Rust type is integrated in one file of `src/types/` (`uuid.rs`, `chrono.rs`, `decimal.rs`, `json.rs`, plus `interval.rs` and `array.rs`), which provides, for that type only, its schema type, its parameter value and its decoder. The PostgreSQL type OIDs used by parameter encoding and decoding live in `src/oid.rs`. Values that a Rust type cannot hold exactly (`NaN` or an out-of-range `numeric`, an infinite timestamp, `24:00:00`) are decoding errors, never approximations.

Application types reach the type system only through derives, never by implementing Elephant's traits by hand. The value, schema-type and decoding traits (`ColumnValue`, `PostgresType`, `Decode`) stay sealed, so Elephant controls their encoding and can change them without breaking users. `#[derive(PgEnum)]` maps a fieldless enum to a PostgreSQL enum by label; `#[derive(PgNewtype)]` maps a single-field tuple struct (`UserId(i64)`) to the type of its field, delegating encoding and decoding to it. A newtype is a distinct type at the API boundary: its columns accept only the newtype, and it joins no operator category (`Numeric`, `Text`), because arithmetic on an identifier is not meaningful. PostgreSQL reports a `DOMAIN` column with its base type's OID, so a newtype over the base type also reads domain columns.

---

# 31. Typed Query Results

Elephant should eventually preserve enough information from typed projections to provide typed results.

For example:

```rust
db.select((
    User::id,
    User::name,
))
.from(User::table)
.all(&database)
.await?
```

should ideally produce values corresponding to:

```text
(Uuid, String)
```

without requiring users to manually decode rows.

The design must balance:

* type safety
* compiler diagnostics
* compile time
* API ergonomics
* internal complexity

Do not preserve generic information through every internal layer merely because it exists at the Query Builder boundary.

Typed result information may be carried separately from the semantic AST when that produces a cleaner design.

---

# 32. Table and Struct Mapping

Elephant may provide procedural macros to reduce schema boilerplate.

A future API may resemble:

```rust
#[derive(Table)]
#[table(name = "users")]
struct User {
    #[primary_key]
    id: Uuid,

    name: String,
    email: String,
    active: bool,
}
```

Macros may generate:

* table metadata
* typed columns
* mapping metadata
* repetitive trait implementations

Macros should not contain Elephant's core query semantics.

The Query Builder, AST and compiler should remain ordinary Rust implementations whenever practical.

---

# 33. Relations

Relations belong primarily to schema metadata.

Elephant may know that:

```text
posts.user_id → users.id
```

but relations must not imply hidden queries or automatic lazy loading.

Joins remain explicit.

For example:

```rust
db.select(...)
    .from(User::table)
    .left_join(
        Post::table,
        Post::user_id.eq(User::id),
    )
```

Relation metadata may improve ergonomics later, but must not turn Elephant into Active Record.

The related rows of many parents are loaded with `for_keys`, an explicit query rather than a relation API: `SelectQuery::for_keys(&column, keys)` adds `column = ANY ($n)`, with the distinct keys as one array parameter, and selects `column` first (`SELECT "posts"."user_id", *`, the AST's `ItemsAndAll` projection when the query selects `*`). Running it fetches once and groups the rows by that first column into `RowsByKey`, decoding the remaining columns as usual. The application calls and awaits it, so it is never a hidden or lazy query, and one round trip serves any number of parents, which avoids N+1 queries. The same operation serves one-to-many and many-to-one. It is rejected on set operations, where the key would be added to the first query only. It does not read foreign-key metadata: the column and the keys are typed, which is what prevents mismatches.

---

# 34. No Active Record

Elephant must not introduce model-instance persistence APIs such as:

```rust
user.save()
user.destroy()
user.update()
```

or class/model-style APIs such as:

```rust
User::find()
User::create()
```

Database operations originate from Elephant's query API.

Models represent data and schema information.

They do not own persistence behavior.

---

# 35. No Hidden Queries

Elephant must never perform unexpected database queries as a side effect of accessing data.

Avoid:

```text
lazy loading
automatic relationship fetching
implicit persistence
automatic reload
implicit database validation
```

Database I/O should always be visible through an execution operation.

---

# 36. Introspection

Introspection lives in `src/introspection/`, behind the `introspection` feature. It belongs to tooling/schema infrastructure and is never required for ordinary query construction.

```text
src/introspection/
├── model.rs      schema model (DatabaseSchema, TableDefinition, ...)
├── catalog.rs    introspect(): reads the model from pg_catalog
├── declared.rs   TableDefinition::declared::<T>() from #[derive(Table)]
├── diff.rs       diff(current, desired) -> Vec<Change>
└── ddl.rs        statements(&[Change]) -> DDL text
```

Rules:

* one schema model is produced both by introspection and by `#[derive(Table)]` metadata; the diff compares two values of it;
* introspection reads `pg_catalog` (never `information_schema`), only the requested schemas, never `pg_catalog`, `information_schema` or `pg_toast`, and skips objects owned by extensions;
* types are `format_type` text, and defaults, generation expressions, checks, index keys and predicates are the server's own SQL (`pg_get_expr`, `pg_get_indexdef`), kept as text and never interpreted as values;
* every model records which kinds of objects it lists completely (`Coverage`). A model read from a database is complete; a declared one is partial. The diff adds an object only when the current model is complete for its kind and drops one only when the desired model is complete, so declared structs never cause unrelated objects to be dropped;
* the diff is a pure, deterministic function. It never infers renames and never applies anything;
* DDL is rendered by `ddl.rs`, not by the query compiler: it is produced from the schema model rather than from the query AST, and has no parameters. It reuses the compiler's identifier quoting;
* supported servers start at PostgreSQL 15 (`MINIMUM_SERVER_VERSION`), the oldest release supported by the PostgreSQL project when this was written.

Views, materialized views, triggers, functions and row level security policies are not introspected.

---

# 37. Migrations

Migrations live in `src/migration/`, behind the `migrate` feature, which enables `introspection` for drafting.

```text
Desired Schema
      │
      ├──────────────┐
      ▼              ▼
Schema Metadata   PostgreSQL Introspection
      │              │
      └──────┬───────┘
             ▼
         Schema Diff
             │
             ▼
          Migration
```

Rules:

* migrations are SQL directories `<version>_<name>/up.sql` with an optional `down.sql`, read from disk or embedded with `embed_migrations!`;
* `Migrator` records version, name, SHA-256 checksum of `up.sql`, time and duration in a control table, holds a session advisory lock while running, applies each script in its own transaction together with its record, and runs scripts marked `-- elephant:no-transaction` one statement at a time outside a transaction;
* scripts run through the simple query protocol (`Connection::execute_script`, internal to the crate), because a migration holds several statements and takes no parameters;
* drafts are written for human review and are never applied automatically.

Migration logic remains separate from runtime query construction: the query builder, compiler and executor do not depend on `introspection` or `migration`.

---

# 38. CLI

The CLI is the `elephant` executable, a binary target of the `elephant` crate behind the `cli` feature, which is off by default (`cargo install elephant --features cli`). It is a tooling layer:

```text
elephant migrate                 apply pending migrations
elephant migrate status          applied, pending, changed and missing migrations
elephant migrate new <name>      empty migration with the current version
elephant migrate revert [N]      revert the last N migrations
elephant migrate generate <name> migration from the declared schema's diff
elephant schema pull             derive(Table) structs (or the schema model as JSON)
elephant schema diff             DDL between the database and the declared schema
elephant console                 the Elephant Console
```

Subcommands are separate words (`migrate status`), following the usual convention, rather than `migrate:status`.

Rules:

* the binary (`src/bin/elephant/`) uses only the library's public API, like any application; the library never depends on the binary, and none of its code is compiled without the `cli` feature;
* the CLI orchestrates library components and does not reimplement them. What it needed from the library was added to the responsible layer: text-format, row-limited queries (`Connection::query_text`, client layer), SQL statement splitting (`migration::split_statements`), a password-free `Display` for `ConnectOptions`, and the schema model as JSON (`introspection`);
* the connection comes from `--database-url`, then `DATABASE_URL`, then `elephant.toml` (a `key = "value"` subset of TOML read by the CLI). No `.env` file is read. The password is never printed;
* the declared schema reaches the CLI as JSON exported by the application (`DatabaseSchema::declared(...).to_json()`), so the CLI never compiles or loads application code;
* argument parsing, the configuration file, tables and JSON output are the CLI's own code. It adds no dependency: the `cli` feature turns on `migrate`, `tls` and tokio's `signal` feature (for Ctrl-C), which only the binary uses.

---

# 39. Elephant Console

The console is part of the CLI and a consumer of Elephant's architecture:

```text
CLI
 │
 ▼
Console
 │
 ├── Connection (text queries, cancellation)
 ├── Introspection
 └── DDL rendering
```

Elephant's core does not depend on the console.

```text
$ elephant console

Elephant 0.1.0
Database: postgres://app@localhost:5432/app
PostgreSQL 18.1

elephant>
```

**Decision: the console accepts SQL, not Rust.** Evaluating Query Builder expressions (`db.select(...)`) would require compiling code for every input or embedding a Rust interpreter, neither of which fits a simple, maintainable tool. The console runs SQL statements (ended by `;`, split with the same splitter as migrations) and inspection commands: `.tables`, `.describe`, `.indexes`, `.schema`, `.explain`, `.explain_analyze`, `.timing`, `.help`, `.quit`. Query Builder evaluation remains future work.

Rules:

* each statement fetches at most a fixed number of rows (`Execute` with a row limit); the rest is never sent, so a large result cannot exhaust memory, and the user is told the result was cut;
* Ctrl-C sends a cancel request for the running statement and keeps the console open;
* PostgreSQL errors show severity, message, SQLSTATE, the position in the statement, detail, hint and the objects involved;
* input is plain lines from standard input, without line editing or history.

---

# 40. Observability

Observability is a cross-cutting concern but must not control architecture.

Elephant integrates with Rust's tracing ecosystem through the optional `tracing` feature. All instrumentation lives in `src/observability.rs`, one function per observation point, so that no other module depends on `tracing` directly.

Useful boundaries include:

```text
query compilation
connection acquisition
query execution
protocol communication
row decoding
```

Core functionality must not depend on logging being configured.

Sensitive parameter values must not be automatically exposed. A query span records the SQL, which contains placeholders, never the bound values; a test enforces this. Server notices are reported as `tracing` events at a level matching their severity.

Observability should inspect architectural boundaries rather than bypass them.

---

# 41. Error Boundaries

Errors should correspond to the layer that owns the failure.

Conceptually:

```text
Query Builder
    → BuildError

Compiler
    → CompileError

Connection
    → ConnectionError

Protocol
    → ProtocolError

PostgreSQL
    → DatabaseError

Decoder
    → DecodeError

Pool
    → PoolError
```

PostgreSQL errors should preserve useful server metadata when available:

```text
SQLSTATE
message
detail
hint
schema
table
column
constraint
```

Errors may later be composed into a convenient public error API.

Internal error ownership should remain clear.

---

# 42. Initial Module Boundaries

Elephant should initially remain a single crate.

A reasonable internal direction is:

```text
src/
├── lib.rs
│
├── schema/
│   ├── mod.rs
│   ├── table.rs
│   ├── column.rs
│   └── identifier.rs
│
├── query/
│   ├── mod.rs
│   ├── select.rs
│   ├── insert.rs
│   ├── update.rs
│   └── delete.rs
│
├── ast/
│   ├── mod.rs
│   ├── expression.rs
│   ├── query.rs
│   ├── select.rs
│   ├── insert.rs
│   ├── update.rs
│   └── delete.rs
│
├── postgres/
│   ├── mod.rs
│   ├── compiler.rs
│   ├── parameter.rs
│   └── types.rs
│
└── error.rs
```

This is a direction, not a requirement to create all files immediately.

Files and modules should only be introduced when their responsibility exists.

Code organization standards are defined in `docs/development.md`.

**Decision: user guides are a documentation-only module.** The guides live in `docs/guide/*.md` and are included in rustdoc as `elephant::guide`, a module that holds no code and is compiled only for documentation and doctests (`cfg(any(doc, doctest))`). One source serves GitHub and docs.rs, and every example in the guides is a doctest, so the guides fail CI when they stop matching the API. Pages that need optional features are compiled only with those features, which docs.rs enables through `package.metadata.docs.rs`.

---

# 43. Future Module Boundaries

As execution capabilities are introduced, additional internal areas may emerge:

```text
src/
├── client/
├── protocol/
├── transport/
├── pool/
├── decode/
├── migration/
└── introspection/
```

These should be created only when required by active milestones.

Do not create empty architecture for future work.

---

# 44. Future Crate Boundaries

If Elephant becomes sufficiently large, components may eventually become independent crates.

Possible workspace:

```text
elephant/
├── elephant
├── elephant-query
├── elephant-macros
├── elephant-postgres
├── elephant-protocol
└── elephant-pool
```

This split is not an initial architectural requirement.

A crate boundary should exist only when there is a concrete reason such as:

* independent compilation
* optional dependency boundaries
* procedural macro requirements
* clearly independent public APIs
* significant build-time benefits
* independent testing/reuse

Until then, prefer a single cohesive crate.

Introspection and migrations stay in the `elephant` crate, behind features: they need crate-internal access (the simple query protocol and identifier quoting) and add no dependency, so a separate crate would only add a public surface to keep stable.

**Decision: one crate, with features.** Users depend on `elephant` alone and turn on what they need (`derive`, `tls`, `migrate`, `cli`, ...). The workspace has a second crate only because Rust requires it: procedural macros must be compiled as their own crate (`elephant-macros`). It is an implementation detail, pulled in by the `derive` feature and never added by users. The CLI is a binary target of `elephant` behind the `cli` feature, not a crate, so it needs no separate installation name or release.

---

# 45. Procedural Macro Boundary

Rust procedural macros require a separate crate when introduced.

When schema derive macros become necessary, a structure such as:

```text
elephant
elephant-macros
```

may therefore be justified.

The macro crate should generate metadata and implementations consumed by Elephant.

It must not become the owner of query semantics.

---

# 46. Query Lifecycle

The complete intended query lifecycle is:

```text
Schema Metadata
      │
      ▼
Typed Query Builder
      │
      ▼
Validation through Rust Types
      │
      ▼
Semantic AST
      │
      ▼
PostgreSQL Compiler
      │
      ▼
CompiledQuery
 ┌──────────────┐
 │ SQL          │
 │ Bindings     │
 └──────┬───────┘
        │
        ▼
Executor
        │
        ▼
Connection / Client
        │
        ▼
PostgreSQL Protocol
        │
        ▼
Transport
        │
        ▼
PostgreSQL
        │
        ▼
Transport
        │
        ▼
Protocol Decoder
        │
        ▼
Rows
        │
        ▼
Type Decoder
        │
        ▼
Typed Rust Result
```

Every major component should fit clearly somewhere in this lifecycle.

If a new component cannot be placed clearly, its responsibility should be reconsidered.

---

# 47. Architectural Invariants

The following rules are invariants of Elephant.

## 47.1 Query Construction Does Not Perform I/O

Building a query never communicates with PostgreSQL.

## 47.2 AST Contains Semantics, Not Rendered SQL

The AST describes the query.

The compiler renders it.

## 47.3 User Values Become Parameters

Values should use PostgreSQL bindings whenever possible.

## 47.4 Identifiers Are Not Values

Identifiers and parameters have separate representations.

## 47.5 Query Builder Is Not the AST

The public fluent API lowers into an internal representation.

## 47.6 AST Does Not Know About Execution

AST nodes do not manage connections or execute themselves.

## 47.7 Compiler Does Not Execute Queries

Compilation produces a `CompiledQuery`.

Nothing more.

## 47.8 Executor Does Not Rebuild Queries

The Executor consumes compiled queries.

## 47.9 Protocol Does Not Know Query Builder Concepts

Wire protocol code remains independent from high-level query construction.

## 47.10 PostgreSQL Is Not Abstracted Away

PostgreSQL-specific capabilities are first-class features.

## 47.11 No Active Record

Persistence does not belong to model instances.

## 47.12 No Hidden Queries

Database I/O is explicit.

## 47.13 Query Compilation Is Deterministic

Equivalent AST input produces deterministic SQL and binding ordering.

## 47.14 Type Safety Must Provide Semantic Value

Complex type machinery must prevent meaningful invalid states or improve useful inference.

## 47.15 Escape Hatches Remain Available

Advanced PostgreSQL usage must remain possible.

## 47.16 Tooling Depends on Core, Never the Reverse

CLI, console, migrations and development tooling may consume core Elephant functionality.

Core query infrastructure must not depend on those tools.

---

# 48. Architectural Decision Rules

When choosing between an ORM-like abstraction and PostgreSQL semantics:

> Prefer PostgreSQL semantics.

When choosing between implicit and explicit behavior:

> Prefer explicit behavior.

When choosing between multi-database compatibility and better PostgreSQL support:

> Prefer PostgreSQL.

When choosing between preserving compile-time information everywhere and keeping internal architecture understandable:

> Preserve compile-time information where it provides concrete value; otherwise prefer a simpler internal representation.

When choosing between clever generic machinery and understandable Rust:

> Prefer understandable Rust.

When choosing between convenience and meaningful compile-time safety:

> Prefer compile-time safety unless the resulting API becomes impractical.

When choosing between speculative flexibility and solving a current requirement:

> Solve the current requirement.

---

# 49. Architectural Change Policy

This document is expected to evolve more slowly than implementation code.

Architecture should not be changed merely because a local implementation becomes inconvenient.

An architectural change is justified when:

* a current milestone exposes a real architectural limitation;
* an invariant prevents a legitimate required capability;
* a dependency boundary is demonstrably incorrect;
* the current design creates unavoidable coupling;
* implementation experience provides evidence for a better boundary.

When an architectural change is required:

1. identify the concrete problem;
2. determine which architectural rule is affected;
3. update this document intentionally;
4. update affected development or milestone documentation;
5. only then implement the new direction.

Do not silently violate architecture and leave documentation outdated.

For significant decisions with meaningful alternatives or long-term consequences, create an Architecture Decision Record.

A future structure may be:

```text
docs/
├── architecture.md
├── development.md
├── adr/
│   ├── 0001-query-ast-representation.md
│   ├── 0002-postgres-driver-strategy.md
│   └── ...
└── milestones/
```

ADR files should explain:

```text
Context
Decision
Alternatives
Consequences
```

They should be introduced when real architectural decisions require them, not preemptively.

---

# 50. Architectural Debugging Model

The architecture should make failures traceable through clear boundaries.

For query construction:

```text
Public API
    │
    ▼
Was the typed operation interpreted correctly?
    │
    ▼
Is the AST correct?
    │
    ▼
Did the compiler render the AST correctly?
    │
    ▼
Are SQL and bindings correct?
```

For future execution:

```text
CompiledQuery
      │
      ▼
Was the connection acquired?
      │
      ▼
Was the query encoded correctly?
      │
      ▼
What did PostgreSQL return?
      │
      ▼
Was the response decoded correctly?
      │
      ▼
Was the Rust result mapped correctly?
```

A defect should be fixed in the layer that owns it.

Do not bypass architectural boundaries to patch symptoms in another layer.

---

# 51. Final Architectural Principle

Elephant should remain understandable as it grows.

Its architecture should make it possible to answer clearly:

```text
Where is a query constructed?

Where is its semantic representation?

Where does PostgreSQL-specific SQL generation happen?

Where are parameters created?

Where does execution begin?

Where is a connection managed?

Where is the PostgreSQL protocol implemented?

Where are rows decoded?

Where does schema metadata live?
```

Each question should point to a clear architectural layer.

The goal is not maximum abstraction.

The goal is a PostgreSQL library whose boundaries remain obvious, whose behavior remains predictable, and whose internals can evolve without turning the project into a tightly coupled system.

Elephant should remain:

> PostgreSQL-first, type-safe, explicit and understandable.
