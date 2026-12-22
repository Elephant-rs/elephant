# Getting started

## Install

```bash
cargo add elephant
```

That is the only dependency a program needs. Elephant needs Rust 1.89 or newer and PostgreSQL 15 or newer.

Elephant is async and runs on [Tokio](https://tokio.rs). `#[elephant::main]` starts the runtime for you, and `#[elephant::test]` does the same for each test:

```rust
#[elephant::main]
async fn main() {
    // await queries here
}

#[elephant::test]
async fn finds_users() {
    // await queries here
}
```

If your application already uses Tokio, for example a web server with axum, keep its `#[tokio::main]` and `#[tokio::test]`: Elephant runs on that runtime, and you can turn the `runtime` feature off.

Add features as you need them, for example `elephant = { version = "0.2", features = ["tls", "chrono", "uuid"] }`. The [features table](crate::guide) lists them all.

## Describe a table

A struct with `#[derive(Table)]` describes a table. Each field is a column; `Option<T>` is a nullable column.

```rust
use elephant::Table;

#[derive(Debug, Table)]
#[table(name = "users")]
pub struct User {
    #[column(primary_key, identity)]
    pub id: i64,
    pub name: String,
    #[column(unique)]
    pub email: String,
    pub bio: Option<String>,
}
```

The derive gives you a typed constant per column (`User::email` is a `Column<String>`), `User::table()`, and the code to decode rows into `User` and insert a `User`. It never reads or writes the database by itself.

## Connect and query

```rust,no_run
use elephant::{Database, Elephant, PoolOptions, Table};

#[derive(Debug, Table)]
#[table(name = "users")]
pub struct User {
    #[column(primary_key, identity)]
    pub id: i64,
    pub name: String,
    #[column(unique)]
    pub email: String,
    pub bio: Option<String>,
}

#[elephant::main]
async fn main() -> Result<(), elephant::Error> {
    // A pool of connections; share it (it is cheap to clone).
    let db = Database::connect(
        PoolOptions::new().max_connections(10),
        "postgres://app:secret@localhost:5432/app",
    )
    .await?;

    // The query builder. It holds no state: create it anywhere.
    let sql = Elephant::new();

    // INSERT ... RETURNING "users"."id"
    let id: i64 = sql
        .insert_into(User::table())
        .values((User::name.set("Ana"), User::email.set("ana@example.com")))
        .returning(User::id)
        .one(&db)
        .await?;

    // SELECT * ... decoded into the struct
    let ana: User = sql
        .select_all()
        .from(User::table())
        .where_(User::id.eq(id))
        .one_as(&db)
        .await?;
    println!("{ana:?}");

    Ok(())
}
```

`.one(&db)` runs the query and expects exactly one row. Its siblings are `.all` (every row), `.optional` (zero or one) and `.execute` (the number of affected rows); see [Execution](crate::guide::execution).

## See the SQL

Any query can show its SQL and parameters without a database. Use it to learn, debug and test:

```rust
# use elephant::{Elephant, Table, Value};
# #[derive(Table)]
# #[table(name = "users")]
# pub struct User { #[column(primary_key, identity)] pub id: i64, pub name: String, pub email: String }
let query = Elephant::new()
    .select((User::id, User::name))
    .from(User::table())
    .where_(User::email.eq("ana@example.com"));

let compiled = query.to_sql().unwrap();
assert_eq!(
    compiled.sql,
    r#"SELECT "users"."id", "users"."name" FROM "users" WHERE "users"."email" = $1"#
);
assert_eq!(compiled.parameters, vec![Value::Text("ana@example.com".into())]);
```

The value is sent as a parameter (`$1`), never written into the SQL text.

## Next

- [Schema](crate::guide::schema): every `#[derive(Table)]` attribute, enums and tables without a struct.
- [Select](crate::guide::select): filters, joins, aggregates and more.
- [AI reference](crate::guide::ai_reference): the whole API on one page.
