# Elephant guide

Elephant is a PostgreSQL-first, type-safe query builder and async driver for Rust. You write queries in Rust that read like SQL, the compiler checks them, and Elephant runs them on its own PostgreSQL driver.

These guides teach Elephant one task at a time. Every Rust example in them compiles: they are tested with the crate, so what you read here is what the current version accepts.

## Where to start

| You want to | Read |
|---|---|
| install Elephant and run a first query | [Getting started](crate::guide::getting_started) |
| describe your tables as Rust structs | [Schema](crate::guide::schema) |
| read data: filters, joins, aggregates, CTEs, windows | [Select](crate::guide::select) |
| write data: insert, upsert, update, delete, `RETURNING` | [Mutations](crate::guide::mutations) |
| run queries, map rows, use transactions | [Execution](crate::guide::execution) |
| know which Rust type maps to which PostgreSQL type | [Types](crate::guide::types) |
| configure connections, TLS, the pool, `LISTEN`, `COPY` | [Connections](crate::guide::connections) |
| handle errors and fix compile errors | [Errors](crate::guide::errors) |
| version your schema with migrations and the CLI | [Migrations](crate::guide::migrations) |
| generate Elephant code with an AI assistant | [AI reference](crate::guide::ai_reference) |

## The model in one minute

```text
#[derive(Table)] struct      →  typed columns:   User::email: Column<String>
Elephant::new().select(..)   →  a query value:   no I/O, can be inspected
query.to_sql()               →  SQL + parameters, without a database
query.all(&db).await         →  runs it:         Vec<row type>
```

- **A query is a value.** Building it never touches the database. Only `.all`, `.one`, `.optional` or `.execute` does, and only when awaited.
- **Types follow columns.** `User::age.eq("18")` does not compile when `age` is an `i32`. A query's row type comes from what it selects.
- **Values are parameters.** `User::email.eq(input)` becomes `"users"."email" = $1`, with `input` sent separately. User data never becomes SQL text.
- **SQL stays visible.** Methods are named after SQL: `select`, `where_`, `inner_join`, `group_by`, `on_conflict`, `returning`. If you know PostgreSQL, you can predict the SQL.
- **Nothing happens implicitly.** There is no `user.save()`, no lazy loading and no hidden query. Every round trip is a query you wrote.

## Features

Elephant is one crate. Turn on what you use:

| Feature | Adds |
|---|---|
| `derive` *(default)* | `#[derive(Table)]`, `#[derive(PgEnum)]` and `#[derive(PgNewtype)]` |
| `runtime` *(default)* | `#[elephant::main]` and `#[elephant::test]`: start the async runtime without a direct Tokio dependency |
| `tls` | TLS with rustls |
| `uuid`, `chrono`, `rust_decimal`, `serde_json` | `uuid`, date/time, `numeric` and `json`/`jsonb` |
| `tracing` | spans and events for queries, connections and the pool |
| `introspection` | read a schema from `pg_catalog` and diff it against your structs |
| `migrate` | versioned SQL migrations (turns on `introspection`) |
| `cli` | the `elephant` command line; adds nothing to the library |
