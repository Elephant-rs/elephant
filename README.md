# 🐘 Elephant

[![crates.io](https://img.shields.io/crates/v/elephant.svg)](https://crates.io/crates/elephant)
[![docs.rs](https://docs.rs/elephant/badge.svg)](https://docs.rs/elephant)
[![CI](https://github.com/Elephant-rs/elephant/actions/workflows/release.yml/badge.svg?branch=main)](https://github.com/Elephant-rs/elephant/actions/workflows/release.yml)

**A PostgreSQL-first, type-safe query builder and async driver for Rust.**

Write queries in Rust that read like SQL, check them at compile time, and run them on a driver built for PostgreSQL alone: no `libpq`, no other databases, no generic SQL abstraction in the way.

```rust
let active: Vec<User> = sql
    .select_all()
    .from(User::table())
    .where_(User::active.eq(true).and(User::name.like("A%")))
    .order_by(User::name.asc())
    .limit(20)
    .all_as(&db)
    .await?;
```

```sql
SELECT * FROM "users" WHERE "users"."active" = $1 AND "users"."name" LIKE $2
ORDER BY "users"."name" ASC LIMIT 20
```

## Why Elephant

- **Mistakes fail at compile time.** `User::age.eq("18")` does not compile when `age` is an `i32`.
- **SQL you can predict.** If you know PostgreSQL, you know what Elephant sends. Call `.to_sql()` on any query to see it.
- **Values are always parameters.** User data never becomes part of the SQL text, so SQL injection is not possible through the builder.
- **PostgreSQL in full:** `RETURNING`, `ON CONFLICT`, CTEs, window functions, `jsonb`, arrays, enums, `COPY`, `LISTEN/NOTIFY`, savepoints and query cancellation.
- **Async from the start**, on Tokio, with a connection pool, TLS (rustls), SCRAM authentication and statement caching.
- **No magic.** No `user.save()`, no hidden queries, no lazy loading. Every round trip to the database is a query you wrote.
- **No N+1, no memory spikes.** Load the related rows of many parents in one query with `for_keys`, and read huge results row by row with `stream`.
- **Your domain types.** `#[derive(PgNewtype)] struct UserId(i64);` makes ids and emails distinct types that cannot be mixed up.
- **Tooling included.** Migrations, schema diff, code generation from an existing database, and an interactive console.

## Install

```bash
cargo add elephant
```

That is the only dependency you need: `#[elephant::main]` starts the async runtime. If your application already uses Tokio (axum, actix, ...), keep your `#[tokio::main]`; Elephant runs on it.

One crate, everything opt-in: turn on only the features you use, for example `elephant = { version = "0.3", features = ["tls", "chrono", "uuid"] }`.

It needs Rust 1.89+ and PostgreSQL 15 or newer. PostgreSQL 18 is tested in CI.

## Quick start

```rust
use elephant::{Database, Elephant, PoolOptions, Table, count_all, excluded};

#[derive(Debug, Table)]
#[table(name = "users")]
pub struct User {
    #[column(primary_key, identity)]
    pub id: i64,
    pub name: String,
    #[column(unique)]
    pub email: String,
    pub active: bool,
}

#[elephant::main]
async fn main() -> Result<(), elephant::Error> {
    let db = Database::connect(
        PoolOptions::new().max_connections(10),
        "postgres://app:secret@localhost:5432/app",
    )
    .await?;
    let sql = Elephant::new();

    // INSERT ... ON CONFLICT ... RETURNING
    let id: i64 = sql
        .insert_into(User::table())
        .values((
            User::name.set("Ana"),
            User::email.set("ana@example.com"),
            User::active.set(true),
        ))
        .on_conflict(&User::email)
        .do_update(User::name.set(excluded(&User::name)))
        .returning(User::id)
        .one(&db)
        .await?;

    // Typed projections: Vec<(i64, String)>
    let names: Vec<(i64, String)> = sql
        .select((User::id, User::name))
        .from(User::table())
        .all(&db)
        .await?;

    // Transactions roll back when dropped without commit()
    let mut tx = db.transaction().await?;
    sql.update(User::table())
        .set(User::active.set(false))
        .where_(User::id.eq(id))
        .execute(&mut tx)
        .await?;
    tx.commit().await?;

    let total: i64 = sql.select(count_all()).from(User::table()).one(&db).await?;
    println!("{total} users, {names:?}");
    Ok(())
}
```

Every query runs with one of these:

| Method | Returns |
|---|---|
| `.all(&db)` / `.all_as::<T, _>(&db)` | `Vec` of rows |
| `.one(&db)` / `.one_as::<T, _>(&db)` | exactly one row, or an error |
| `.optional(&db)` / `.optional_as::<T, _>(&db)` | `Option` of a row |
| `.execute(&db)` | number of affected rows |
| `.to_sql()` | the SQL and parameters, without a database |

The executor can be the pool (`&db`), a pooled or plain connection, a transaction or a savepoint (`&mut tx`).

## Features

| Feature | Adds |
|---|---|
| `derive` *(default)* | `#[derive(Table)]`, `#[derive(PgEnum)]` and `#[derive(PgNewtype)]` |
| `runtime` *(default)* | `#[elephant::main]` and `#[elephant::test]`, so you need no direct Tokio dependency |
| `tls` | TLS with rustls (`sslmode=require`, `verify-full`, client certificates) |
| `uuid`, `chrono`, `rust_decimal`, `serde_json` | `uuid`, date/time, `numeric` and `json`/`jsonb` types |
| `tracing` | spans and events for queries, connections and the pool |
| `introspection` | read a schema from `pg_catalog` and diff it against your structs |
| `migrate` | versioned SQL migrations, embeddable in your binary |
| `cli` | the `elephant` command line (see below); adds nothing to your build when off |

`interval`, arrays (`Vec<T>`) and PostgreSQL enums need no feature.

## Migrations and the CLI

```bash
cargo install elephant --features cli
export DATABASE_URL=postgres://app:secret@localhost:5432/app

elephant migrate new create_users    # migrations/<version>_create_users/{up,down}.sql
elephant migrate                     # apply pending migrations
elephant migrate status              # applied / pending / changed / missing
elephant migrate revert              # undo the last one (asks first)
elephant schema pull                 # generate #[derive(Table)] structs from a live database
elephant schema diff                 # DDL between the database and your structs
elephant console                     # SQL console with .tables, .describe, .explain, ...
```

To run the migrations at startup, embed them in your binary (feature `migrate`):

```rust
use elephant::migration::{Migrator, embed_migrations};

let mut connection = db.acquire().await?;
Migrator::new(embed_migrations!("migrations")).run(&mut connection).await?;
```

Run `elephant --help` for every option. The CLI reads its configuration from `--database-url`, then `DATABASE_URL`, then `elephant.toml`.

## For AI assistants

The [AI reference](https://docs.rs/elephant/latest/elephant/guide/ai_reference/) has the full rules, recipes and mistakes to avoid. The essentials:

- Start every query from `Elephant::new()`. A query only touches the database when `.all`, `.one`, `.optional` or `.execute` is awaited.
- Columns are associated constants of the derived struct: `User::email` is a `Column<String>`. Build predicates from them: `.eq`, `.ne`, `.gt`, `.gte`, `.lt`, `.lte`, `.like`, `.is_null`, `.and`, `.or`.
- `WHERE` is written `.where_(..)`, because `where` is a Rust keyword. `INSERT` takes assignments: `Column.set(value)`, in a tuple for several columns.
- `#[table(name = "...")]` is required and never guessed. A nullable column is an `Option<T>` field. Columns the database fills (`identity`, `default`) are declared as such.
- `UPDATE` and `DELETE` without `.where_` do not compile unless you call `.all_rows()`, so every table-wide change is visible in the code.
- Errors are `elephant::Error`. A PostgreSQL error keeps its SQLSTATE, message, detail and constraint.
- When unsure what SQL a query produces, call `.to_sql()`.

## Documentation

- **[Guide](https://docs.rs/elephant/latest/elephant/guide/)**: Elephant task by task, from the first query to migrations, with examples compiled on every release. Also readable here in [`docs/guide/`](docs/guide/README.md).
- **[AI reference](https://docs.rs/elephant/latest/elephant/guide/ai_reference/)**: the whole API, rules and recipes on one page. Point your AI assistant at it.
- [API reference](https://docs.rs/elephant): every type and method
- [Architecture](docs/architecture.md): layers and design decisions
- [Roadmap](docs/milestones/README.md): what each milestone delivered
- [Changelog](CHANGELOG.md)

## Development

```bash
cargo fmt --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test                                         # no database needed

eval "$(scripts/test-postgres.sh start --tls)"     # isolated PostgreSQL on port 54329
cargo test --workspace --all-features -- --include-ignored
scripts/test-postgres.sh stop
```

### Releasing

Users depend only on `elephant`. The derive macros live in `elephant-macros`, because Rust requires procedural macros to be their own crate; it is released with `elephant`, at the same version.

1. Set the new version in both `Cargo.toml` files and in `elephant`'s dependency on `elephant-macros`, and add a `## [x.y.z]` entry to `CHANGELOG.md`.
2. Run `scripts/release-check.sh x.y.z`.
3. Commit, then push a tag: `git tag vx.y.z && git push origin vx.y.z`.

One workflow, [`release.yml`](.github/workflows/release.yml), checks every pull request and push to `main`. On a version tag it runs the same checks and, only if they all pass, publishes `elephant-macros` and then `elephant` to crates.io (Trusted Publishing, environment `crates-io`) and creates the GitHub release from the changelog entry.

## License

MIT
