# AI reference

A dense reference of the whole API, for AI assistants generating Elephant code and for developers who want everything on one page. Every rule here is enforced by the compiler or verified by tests.

## Rules

1. Dependencies: `cargo add elephant` is enough. Start the runtime with `#[elephant::main] async fn main()` and write async tests with `#[elephant::test]`. Do not add Tokio just for that; if the project already has `#[tokio::main]` (axum, actix), keep it.
2. Import from the crate root: `use elephant::{Database, Elephant, PoolOptions, Table, ...};`. Functions (`count`, `sum`, `coalesce`, `excluded`, `exists`, `row_number`, ...) are root items too.
3. A table is a struct with `#[derive(Table)]` and a **required** `#[table(name = "...")]`. Nullable columns are `Option<T>` fields. Columns are associated constants: `User::email` is a `Column<String>`; the table is `User::table()`.
4. Every query starts from `Elephant::new()` (a unit struct with no state). Building a query does no I/O.
5. Run a query with `.all(&db)`, `.one(&db)`, `.optional(&db)` or `.execute(&db)`, and `.await` it. `.all_as::<T, _>(&db)`, `.one_as::<T, _>(&db)`, `.optional_as::<T, _>(&db)` decode into a struct or tuple (the `_` is the executor; or annotate the variable, `let users: Vec<User> = q.all_as(&db).await?`). For large results use `.stream_as::<T>(&db)` and `while let Some(row) = stream.next().await? { }` instead of `.all`.
6. The filter method is **`where_`** (trailing underscore). Comparisons: `eq ne gt gte lt lte between in_ in_subquery eq_any ne_all is_null is_not_null like ilike`; combine with `.and(..)`, `.or(..)`, `!expr`.
7. Inserts and updates take **assignments**: `Column.set(value)`; several in a tuple: `.values((A.set(1), B.set(2)))`, `.set((A.set(1), B.set(2)))`.
8. `UPDATE` and `DELETE` must have `.where_(..)` or an explicit `.all_rows()`; otherwise `.execute` does not exist.
9. Conflict targets and `excluded` take **references**: `.on_conflict(&User::email)`, `excluded(&User::name)`.
10. Values are always parameters. Never build SQL with `format!`. For SQL the builder lacks, use `Elephant::new().raw("... $1 ...").bind(value)`.
11. Transactions: `let mut tx = db.transaction().await?;` run queries with `&mut tx`; `tx.commit().await?`. Dropping without commit rolls back.
12. Errors are `elephant::Error`. Database errors: `error.as_database_error()` then `.code()` (SQLSTATE, e.g. `"23505"`) and `.constraint()`.
13. There is no ORM layer: no `save()`, `find()` or lazy loading. Joins are written with an explicit `ON`. To load related rows of many parents, never query inside a loop (N+1): use one query, `.for_keys(&Post::user_id, users.iter().map(|u| u.id)).all_as::<Post>(&db)`, then `posts.of(&user.id)`.

## Setup

```rust,no_run
use elephant::{Database, PoolOptions};

#[elephant::main]
async fn main() -> Result<(), elephant::Error> {
    let db = Database::connect(
        PoolOptions::new().max_connections(10),
        &std::env::var("DATABASE_URL").unwrap(),
    )
    .await?;
    // Clone `db` into handlers / application state; it is a shared pool.
    Ok(())
}
```

## Recipes

Every snippet below compiles against these tables:

```rust
use elephant::{Table, PgEnum};

#[derive(Debug, Clone, Copy, PartialEq, PgEnum)]
#[pg_enum(name = "role")]
pub enum Role { Admin, Member }

#[derive(Debug, Table)]
#[table(name = "users")]
pub struct User {
    #[column(primary_key, identity)]
    pub id: i64,
    #[column(unique)]
    pub email: String,
    pub name: String,
    pub role: Role,
    pub deleted_at: Option<i64>,
}

#[derive(Debug, Table)]
#[table(name = "posts")]
pub struct Post {
    #[column(primary_key, identity)]
    pub id: i64,
    #[column(references = "users.id")]
    pub author_id: i64,
    pub title: String,
    pub views: i32,
}
```

```rust,no_run
# use elephant::{Database, Elephant, Table, PgEnum, Window, count, count_all, excluded, row_number, sum};
# #[derive(Debug, Clone, Copy, PartialEq, PgEnum)] #[pg_enum(name = "role")] pub enum Role { Admin, Member }
# #[derive(Debug, Table)] #[table(name = "users")]
# pub struct User { #[column(primary_key, identity)] pub id: i64, #[column(unique)] pub email: String, pub name: String, pub role: Role, pub deleted_at: Option<i64> }
# #[derive(Debug, Table)] #[table(name = "posts")]
# pub struct Post { #[column(primary_key, identity)] pub id: i64, pub author_id: i64, pub title: String, pub views: i32 }
# async fn recipes(db: &Database) -> Result<(), elephant::Error> {
let sql = Elephant::new();

// Get by primary key, or None
let user: Option<User> = sql.select_all().from(User::table())
    .where_(User::id.eq(1)).optional_as(db).await?;

// List with filter, order and pagination
let page: Vec<User> = sql.select_all().from(User::table())
    .where_(User::deleted_at.is_null().and(User::role.eq(Role::Member)))
    .order_by(User::name.asc()).limit(20).offset(0)
    .all_as(db).await?;

// Selected columns as a tuple
let emails: Vec<(i64, String)> = sql.select((User::id, User::email))
    .from(User::table()).all(db).await?;

// Count
let total: i64 = sql.select(count_all()).from(User::table()).one(db).await?;

// Exists
let taken: bool = sql.select(count_all()).from(User::table())
    .where_(User::email.eq("a@b.c")).one(db).await? > 0;

// Search, case-insensitive
let found: Vec<String> = sql.select(User::name).from(User::table())
    .where_(User::name.ilike(format!("%{}%", "ana"))).all(db).await?;

// Many ids, one parameter
let some: Vec<User> = sql.select_all().from(User::table())
    .where_(User::id.eq_any(vec![1_i64, 2, 3])).all_as(db).await?;

// Insert and get the id
let id: i64 = sql.insert_into(User::table())
    .values((User::email.set("a@b.c"), User::name.set("Ana"), User::role.set(Role::Member)))
    .returning(User::id).one(db).await?;

// Upsert
sql.insert_into(User::table())
    .values((User::email.set("a@b.c"), User::name.set("Ana"), User::role.set(Role::Member)))
    .on_conflict(&User::email)
    .do_update(User::name.set(excluded(&User::name)))
    .execute(db).await?;

// Update, returning the number of rows
let changed: u64 = sql.update(User::table())
    .set(User::name.set("Ana Maria"))
    .where_(User::id.eq(id)).execute(db).await?;

// Increment
sql.update(Post::table()).set(Post::views.set(Post::views.add(1)))
    .where_(Post::id.eq(10)).execute(db).await?;

// Soft delete / hard delete
sql.update(User::table()).set(User::deleted_at.set(Some(1_700_000_000_i64)))
    .where_(User::id.eq(id)).execute(db).await?;
sql.delete_from(User::table()).where_(User::id.eq(id)).execute(db).await?;

// Join + group by + having
let top: Vec<(String, i64)> = sql
    .select((User::name, count(Post::id)))
    .from(User::table())
    .inner_join(Post::table(), Post::author_id.eq(User::id))
    .group_by((User::id, User::name))
    .having(count(Post::id).gte(5))
    .all(db).await?;

// Left join: joined columns may be NULL, decode them as Option
let with_posts: Vec<(String, Option<String>)> = sql
    .select((User::name, Post::title))
    .from(User::table())
    .left_join(Post::table(), Post::author_id.eq(User::id))
    .all_as(db).await?;

// Window function: rank posts per author
let ranked: Vec<(String, i64)> = sql
    .select((Post::title, row_number().over(
        Window::new().partition_by(Post::author_id).order_by(Post::views.desc()))))
    .from(Post::table())
    .all(db).await?;

// Sum: SUM over no rows is NULL, so decode it as Option
let views: Option<i64> = sql.select(sum(Post::views)).from(Post::table()).one_as(db).await?;

// Transaction
let mut tx = db.transaction().await?;
sql.delete_from(Post::table()).where_(Post::author_id.eq(id)).execute(&mut tx).await?;
sql.delete_from(User::table()).where_(User::id.eq(id)).execute(&mut tx).await?;
tx.commit().await?;

// Raw SQL with parameters
let rows: Vec<(i64, String)> = sql
    .raw("SELECT id, name FROM users WHERE name ILIKE $1 ORDER BY id LIMIT $2")
    .bind("an%").bind(5_i64)
    .all_as(db).await?;
# Ok(()) }
```

## Type mapping

`bool`, `i16`/`i32`/`i64` (`smallint`/`integer`/`bigint`), `f32`/`f64`, `String` (`text`), `Vec<u8>` (`bytea`), `Vec<T>` (arrays), `elephant::Interval`, `#[derive(PgEnum)]` (PostgreSQL enums), `#[derive(PgNewtype)]` on `struct UserId(i64);` (stored as the field's type; columns of `UserId` accept only `UserId`); with features: `uuid::Uuid`, `chrono::{NaiveDate, NaiveTime, NaiveDateTime, DateTime<Utc>}`, `rust_decimal::Decimal` (`numeric`), `serde_json::Value` and `elephant::Json<T>` (`jsonb`). `Option<T>` is nullable. No unsigned integers. Aggregates: `count`/`count_all` give `i64`; `sum` of `i16`/`i32` gives `i64`, of `f64` gives `f64`; `sum` of `i64` and `avg` of integers give `numeric` (`rust_decimal` feature); `avg` of floats gives `f64`. `SUM`, `AVG`, `MIN` and `MAX` over no rows are `NULL`: decode them with `.one_as::<Option<_>, _>(&db)`.

## Do not

| Do not | Do |
|---|---|
| `.where(..)` | `.where_(..)` |
| `format!("... = '{v}'")` in SQL | `.eq(v)`, or `raw("... $1").bind(v)` |
| `.update(t).set(..).execute(db)` to change every row | add `.all_rows()` explicitly |
| `.on_conflict(User::email)` | `.on_conflict(&User::email)` |
| decode a nullable or left-joined column as `T` | decode it as `Option<T>` |
| `.one()` for a row that may not exist | `.optional()` |
| `u32`/`u64` fields | `i32`/`i64` |
| add `tokio` only for `#[tokio::main]` | `#[elephant::main]` / `#[elephant::test]` |
| invent methods like `User::find`, `user.save()`, `.include(..)` | write the query |
| guess the table name | always write `#[table(name = "...")]` |
| keep a `Connection` per request | use the pool, `&db` |

## Where to look

[`Elephant`](crate::Elephant) (query entry points), [`SelectQuery`](crate::SelectQuery), [`InsertInto`](crate::InsertInto), [`InsertQuery`](crate::InsertQuery), [`UnfilteredUpdate`](crate::UnfilteredUpdate), [`UnfilteredDelete`](crate::UnfilteredDelete), [`Column`](crate::Column), [`Expression`](crate::Expression), [`Database`](crate::Database), [`Transaction`](crate::Transaction), [`Error`](crate::Error).
