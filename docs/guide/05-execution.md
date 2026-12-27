# Execution

## Running a query

A query does nothing until you run it with one of these methods and `.await` the result:

| Method | Returns | Fails when |
|---|---|---|
| `.all(executor)` | `Vec<Row>` | - |
| `.one(executor)` | `Row` | zero rows or more than one |
| `.optional(executor)` | `Option<Row>` | more than one row |
| `.execute(executor)` | `u64`, the affected rows | - |
| `.all_as::<T>(executor)` | `Vec<T>` | - |
| `.one_as::<T>(executor)` / `.optional_as::<T>(executor)` | `T` / `Option<T>` | as `one` / `optional` |
| `.stream(executor)` / `.stream_as::<T>(executor)` | [`RowStream`](crate::RowStream), rows one at a time | see [Streaming](#streaming) |
| `.for_keys(&column, keys).all(executor)` / `.all_as::<T>(executor)` | [`RowsByKey`](crate::RowsByKey), rows grouped by key | see [Related rows](#related-rows-without-n1-queries) |

`Row` is the row type the query's projection gives (`String`, `(i64, String)`, ...; see [Select](crate::guide::select)). The `_as` variants decode into another type: a struct that derives `Table`, or a tuple with `Option<T>` where you expect `NULL`.

`.one` and `.optional` fail with [`Error::RowCount`](crate::Error::RowCount) instead of silently picking a row.

## Executors

The same query runs on any executor:

| Executor | Pass it as | Use |
|---|---|---|
| [`Database`](crate::Database), the pool | `&db` | the default: each query takes a connection and gives it back |
| [`PooledConnection`](crate::PooledConnection) | `&mut conn` | several queries on one connection (session settings, temp tables) |
| [`Connection`](crate::Connection) | `&mut conn` | a single connection, without a pool (scripts, tools) |
| [`Transaction`](crate::Transaction) | `&mut tx` | queries inside `BEGIN ... COMMIT` |
| [`Savepoint`](crate::Savepoint) | `&mut sp` | queries inside a savepoint |

```rust,no_run
# use elephant::{Database, Elephant, PoolOptions, count_all, Table};
# #[derive(Table)] #[table(name = "users")] pub struct User { pub id: i64 }
# async fn example() -> Result<(), elephant::Error> {
let db = Database::connect(PoolOptions::new(), "postgres://app@localhost/app").await?;
let total = Elephant::new().select(count_all()).from(User::table());

let a: i64 = total.one(&db).await?;              // pool

let mut conn = db.acquire().await?;              // one pooled connection
let b: i64 = total.one(&mut conn).await?;

let mut tx = db.transaction().await?;            // a transaction
let c: i64 = total.one(&mut tx).await?;
tx.commit().await?;
# Ok(()) }
```

`Database` is cheap to clone and safe to share between tasks: put it in your application state. Build queries anywhere; `Elephant::new()` holds no state.

## Mapping rows

### Typed projections

Most of the time the projection already has the type you want:

```rust,no_run
# use elephant::{Database, Elephant, Table};
# #[derive(Table)] #[table(name = "users")] pub struct User { pub id: i64, pub name: String, pub bio: Option<String> }
# async fn example(db: &Database) -> Result<(), elephant::Error> {
let rows: Vec<(i64, String, Option<String>)> = Elephant::new()
    .select((User::id, User::name, User::bio))
    .from(User::table())
    .all(db)
    .await?;
# Ok(()) }
```

### Into a struct

`.all_as::<T>()` decodes rows into any [`FromRow`](crate::FromRow) type. A struct that derives `Table` matches columns to fields **by name**, so select the columns the struct has, usually with `select_all()`:

```rust,no_run
# use elephant::{Database, Elephant, Table};
#[derive(Debug, Table)]
#[table(name = "users")]
pub struct User {
    pub id: i64,
    pub name: String,
    pub bio: Option<String>,
}

# async fn example(db: &Database) -> Result<(), elephant::Error> {
let users: Vec<User> = Elephant::new()
    .select_all()
    .from(User::table())
    .where_(User::bio.is_not_null())
    .all_as(db)
    .await?;
# Ok(()) }
```

A missing column, a `NULL` in a non-`Option` field or an incompatible type is a [`DecodeError`](crate::DecodeError) naming the column, never a panic.

### Reading a `Row` by hand

`select_all()` and raw SQL return [`Row`](crate::Row)s. Read values by name or position with `row.get::<T, _>(..)`:

```rust,no_run
# use elephant::{Database, Elephant, Row};
# async fn example(db: &Database) -> Result<(), Box<dyn std::error::Error>> {
let rows: Vec<Row> = Elephant::new().raw("SELECT id, name FROM users").all(db).await?;
for row in &rows {
    let id: i64 = row.get("id")?;
    let name: String = row.get(1)?;
    println!("{id} {name}");
}
# Ok(()) }
```

## Raw SQL

For SQL the builder does not express, [`Elephant::raw`](crate::Elephant::raw) runs any statement. Values still go as parameters: write `$1`, `$2`, ... and `.bind(..)` them in order.

```rust,no_run
# use elephant::{Database, Elephant};
# async fn example(db: &Database) -> Result<(), elephant::Error> {
let sql = Elephant::new();

sql.raw("CREATE INDEX CONCURRENTLY IF NOT EXISTS users_email ON users (email)")
    .execute(db)
    .await?;

#[derive(Debug, elephant::Table)]
#[table(name = "users")]
struct Found { id: i64, name: String }

// Trigram similarity, from the pg_trgm extension.
let found: Vec<Found> = sql
    .raw("SELECT id, name FROM users WHERE name % $1 ORDER BY similarity(name, $1) DESC LIMIT $2")
    .bind("ana")
    .bind(10_i64)
    .all_as(db)
    .await?;
# Ok(()) }
```

Never format values into the SQL string (`format!("... '{input}'")`): bind them.

## Streaming

`.all` collects every row into a `Vec`. For results too large for memory, such as exports, reports or batch jobs, `.stream` reads and decodes the rows one at a time as the server sends them:

```rust,no_run
# use elephant::{Database, Elephant, Table};
# #[derive(Debug, Table)] #[table(name = "users")] pub struct User { pub id: i64, pub name: String }
# async fn example(db: &Database) -> Result<(), elephant::Error> {
let mut users = Elephant::new()
    .select_all()
    .from(User::table())
    .order_by(User::id.asc())
    .stream_as::<User>(db)
    .await?;

while let Some(user) = users.next().await? {
    println!("{user:?}");
}
# Ok(()) }
```

- Memory stays flat: only the rows being processed are held, and the server waits while your code works.
- The stream holds its session until it is dropped. On `&db` it keeps one pooled connection; on `&mut conn` or `&mut tx` the borrow ends when the stream is dropped, so you cannot run another query on that session meanwhile (it does not compile).
- An error in a later row, such as a division by zero, is returned by `next` after the rows before it.
- Stopping early leaves the session usable: drop the stream. Before its next query the session reads the rest of the result, or cancels the statement if the rest does not arrive within 100 ms.
- **Inside a transaction, a cancelled statement aborts the transaction**, as any failed statement does in PostgreSQL: the next query fails with `25P02` and `commit` returns [`TransactionError::RolledBack`](crate::TransactionError::RolledBack). If you may stop early in a transaction, bound the query (`LIMIT`, a narrower `WHERE`), or stream it in a savepoint and roll the savepoint back when you stop.

## Related rows without N+1 queries

Loading the posts of 50 users with one query per user is 51 round trips. [`for_keys`](crate::SelectQuery::for_keys) loads the related rows of every parent in **one** query and groups them by key:

```rust,no_run
# use elephant::{Database, Elephant, Table};
# #[derive(Debug, Table)] #[table(name = "users")] pub struct User { pub id: i64, pub name: String }
# #[derive(Debug, Table)] #[table(name = "posts")] pub struct Post { pub id: i64, pub user_id: i64, pub title: String }
# async fn example(db: &Database) -> Result<(), elephant::Error> {
let sql = Elephant::new();
let users: Vec<User> = sql.select_all().from(User::table()).limit(50).all_as(db).await?;

let posts = sql
    .select_all()
    .from(Post::table())
    .order_by(Post::id.desc())
    .for_keys(&Post::user_id, users.iter().map(|user| user.id))
    .all_as::<Post>(db)
    .await?;

for user in &users {
    println!("{} wrote {} posts", user.name, posts.of(&user.id).len());
}
# Ok(()) }
```

```sql
SELECT "posts"."user_id", * FROM "posts" WHERE "posts"."user_id" = ANY ($1) ORDER BY "posts"."id" DESC
-- $1 = the distinct user ids, as one array
```

- Nothing is loaded behind your back: `for_keys` is a query you write and await, like any other. Elephant has no lazy loading.
- The key column is selected first and used to group the rows; `posts.of(&id)` is empty for a parent without rows, and `posts.take(&id)` moves the rows out without cloning.
- The same call loads the other direction (many-to-one): `users.for_keys(&User::id, posts.iter().map(|post| post.user_id))`, then `authors.of(&post.user_id).first()`.
- `ORDER BY` orders the rows within each key; `LIMIT` applies to the whole result, not per key.
- Keys must have the column's type (newtype keys such as `UserId` work) and implement `Eq + Hash`. For a nullable column, the keys are `Some(id)`.

## Transactions

```rust,no_run
# use elephant::{Database, Elephant, Table};
# #[derive(Table)] #[table(name = "accounts")] pub struct Account { pub id: i64, pub balance: i64 }
# async fn example(db: &Database) -> Result<(), elephant::Error> {
let sql = Elephant::new();
let mut tx = db.transaction().await?;

sql.update(Account::table())
    .set(Account::balance.set(Account::balance.sub(100)))
    .where_(Account::id.eq(1))
    .execute(&mut tx)
    .await?;
sql.update(Account::table())
    .set(Account::balance.set(Account::balance.add(100)))
    .where_(Account::id.eq(2))
    .execute(&mut tx)
    .await?;

tx.commit().await?;
# Ok(()) }
```

- **Dropping a transaction without `commit()` rolls it back.** An early return with `?` never leaves half a change.
- `tx.rollback().await?` rolls back explicitly.
- `db.transaction()` takes a connection from the pool for the whole transaction; `conn.transaction()` uses a connection you already hold.

### Isolation and options

```rust,no_run
# use elephant::{Database, IsolationLevel, TransactionOptions};
# async fn example(db: &Database) -> Result<(), elephant::Error> {
let tx = db
    .transaction_with(TransactionOptions::new().isolation(IsolationLevel::Serializable).read_only())
    .await?;
# tx.commit().await?;
# Ok(()) }
```

`SERIALIZABLE` and `REPEATABLE READ` transactions can fail with a serialization error when they conflict; retry them:

```rust,no_run
# use elephant::{Database, Error, IsolationLevel, TransactionOptions};
# async fn transfer(db: &Database) -> Result<(), Error> { Ok(()) }
# async fn example(db: &Database) -> Result<(), Error> {
loop {
    match transfer(db).await {
        Err(error) if error.as_database_error().is_some_and(|e| e.is_serialization_failure()) => continue,
        result => break result,
    }
}
# }
```

### Savepoints

A savepoint is a transaction inside a transaction. Like transactions, dropping one without `release()` rolls back to it, and they nest:

```rust,no_run
# use elephant::{Database, Elephant};
# async fn example(db: &Database) -> Result<(), elephant::Error> {
let sql = Elephant::new();
let mut tx = db.transaction().await?;
sql.raw("INSERT INTO audit (event) VALUES ('import started')").execute(&mut tx).await?;

let mut sp = tx.savepoint().await?;
match sql.raw("INSERT INTO items SELECT * FROM staging").execute(&mut sp).await {
    Ok(_) => sp.release().await?,
    Err(_) => sp.rollback().await?, // the audit row survives
}

tx.commit().await?;
# Ok(()) }
```

### Advisory locks

`tx.advisory_xact_lock(key)` and `tx.try_advisory_xact_lock(key)` take a lock released at the end of the transaction. On a connection, `advisory_lock`, `try_advisory_lock` and `advisory_unlock` take session locks.

## Statement cache

Elephant prepares each distinct SQL text once per connection and reuses the prepared statement, so queries built in a loop or a handler pay the parse cost once. The cache size is set with [`ConnectOptions::statement_cache_capacity`](crate::ConnectOptions::statement_cache_capacity); see [Connections](crate::guide::connections).

**After a schema change, a cached statement can fail once per connection.** When `ALTER TABLE` changes the columns a prepared statement returns (a column's type, or any added or dropped column under `SELECT *`), PostgreSQL refuses to run it with `0A000` *cached plan must not change result type*. Elephant then forgets that statement on that connection, so the next run prepares it again and succeeds; it does not retry by itself, because the failed statement may have been part of a transaction, which the error aborted. Changes that keep the result columns (a new index, a constraint, a column outside the select list) are replanned silently.

To avoid the error:

- run migrations before the application opens its pool, which is the usual deploy order;
- otherwise, outside a transaction, retry a query once when `error.as_database_error()` has code `0A000`;
- or disable the cache with `statement_cache_capacity(0)`, at the cost of parsing every statement.
