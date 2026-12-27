# Errors

Elephant reports problems in two places: mistakes in how a query is written fail **at compile time**, and problems with the database or the data fail **at run time** with an [`Error`](crate::Error). It never panics on a recoverable error.

## Run-time errors

Every async method returns `Result<T, elephant::Error>`. `Error` says which layer failed:

| Variant | Cause | Typical fix |
|---|---|---|
| `Database(DatabaseError)` | PostgreSQL rejected the statement | read the SQLSTATE and message |
| `Connection(ConnectionError)` | network, TLS, authentication, timeout | check the URL, credentials, `sslmode`, timeouts |
| `Pool(PoolError)` | no connection became free within `acquire_timeout` | raise `max_connections`, find long transactions |
| `Decode(DecodeError)` | a value does not fit the Rust type | use `Option<T>` for nullable columns, match the types |
| `RowCount(RowCountError)` | `.one()` got 0 or several rows, `.optional()` several | use `.optional()` or add a filter |
| `Transaction(TransactionError)` | the transaction was already rolled back | start a new transaction |
| `Compile(CompileError)` | a query that cannot be rendered: an `INSERT` with no rows, rows assigning different columns, a `JOIN` without `FROM` | build the query with the missing parts; `to_sql()` shows it before running |
| `Protocol(ProtocolError)` | an unexpected message from the server | report it: it is a bug or an incompatible server |

`Error` implements `std::error::Error` and `Display`, so it works with `?`, `anyhow` and `thiserror`.

### Database errors and SQLSTATE

[`DatabaseError`](crate::DatabaseError) carries everything PostgreSQL sent: `code()` (the SQLSTATE), `message()`, `detail()`, `hint()`, `constraint()`, `table()`, `column()`, `position()` and more. Match on the SQLSTATE, not on the message text, which depends on the server's language:

```rust,no_run
# use elephant::{Database, Elephant, Error, Table};
# #[derive(Table)] #[table(name = "users")] pub struct User { pub email: String }
pub enum SignupError {
    EmailTaken,
    Other(Error),
}

pub async fn sign_up(db: &Database, email: &str) -> Result<(), SignupError> {
    let result = Elephant::new()
        .insert_into(User::table())
        .values(User::email.set(email))
        .execute(db)
        .await;

    match result {
        Ok(_) => Ok(()),
        Err(error) => match error.as_database_error() {
            // 23505: unique_violation
            Some(db_error) if db_error.code() == "23505"
                && db_error.constraint() == Some("users_email_key") => Err(SignupError::EmailTaken),
            _ => Err(SignupError::Other(error)),
        },
    }
}
```

Common SQLSTATEs:

| Code | Name | Meaning |
|---|---|---|
| `23505` | `unique_violation` | duplicate key |
| `23503` | `foreign_key_violation` | the referenced row does not exist, or is still referenced |
| `23502` | `not_null_violation` | a required column got `NULL` |
| `23514` | `check_violation` | a `CHECK` constraint failed |
| `40001` | `serialization_failure` | retry the transaction ([`is_serialization_failure`](crate::DatabaseError::is_serialization_failure)) |
| `40P01` | `deadlock_detected` | retry the transaction ([`is_deadlock`](crate::DatabaseError::is_deadlock)) |
| `57014` | `query_canceled` | cancelled by a `CancelToken` or a statement timeout |
| `42P01` | `undefined_table` | the table does not exist: run your migrations |
| `42703` | `undefined_column` | the column does not exist: the struct and the table disagree |

The full list is in the [PostgreSQL documentation](https://www.postgresql.org/docs/current/errcodes-appendix.html).

### "Not found" is not an error

Use `.optional()` when a row may not exist, and keep `.one()` for rows that must exist:

```rust,no_run
# use elephant::{Database, Elephant, Table};
# #[derive(Debug, Table)] #[table(name = "users")] pub struct User { pub id: i64, pub name: String }
# async fn example(db: &Database, id: i64) -> Result<(), elephant::Error> {
let user: Option<User> = Elephant::new()
    .select_all()
    .from(User::table())
    .where_(User::id.eq(id))
    .optional_as(db)
    .await?;

match user {
    Some(user) => println!("{}", user.name),
    None => println!("404"),
}
# Ok(()) }
```

## Compile-time errors

Elephant's errors are written to point at the fix. The common ones:

| You wrote | The compiler says | Fix |
|---|---|---|
| `User::age.eq("18")` with `age: i32` | `` `&str` cannot be compared with an expression of type `i32` `` | compare with a value of the column's type |
| `.where(..)` | expected identifier, found keyword `where` | the method is `where_` |
| `update(..).set(..).execute(db)` | no method named `execute` found for `UnfilteredUpdate` | add `.where_(..)`, or `.all_rows()` to change every row |
| `delete_from(..).execute(db)` | no method named `execute` found for `UnfilteredDelete` | the same: `.where_(..)` or `.all_rows()` |
| `.on_conflict(User::email)` | `Column<String>: IntoColumnList` is not satisfied | pass references: `.on_conflict(&User::email)` |
| `excluded(User::name)` | `` mismatched types: expected `&Column<_>` `` | `excluded(&User::name)` |
| a `u64` field | `` `u64` has no PostgreSQL type mapping in Elephant `` | use `i64` (PostgreSQL has no unsigned integers) |
| `#[derive(Table)]` without `#[table(name = "...")]` | `#[derive(Table)] requires #[table(name = "...")]: Elephant never guesses table names` | add the attribute |
| a `Json<T>` field | `` the trait bound `T: Clone` is not satisfied `` | derive `Clone` for `T` |
| `.select((a, b, ..., m))` with 13 items | `` the trait bound `(..., ...): IntoExpression` is not satisfied `` | select 12 items or fewer, or use `select_all()` and a struct |
| `let users: Vec<User> = ... .all_as(&db)` after `.select((User::id, User::name))` | `` `(i64, String)` is not a type Elephant decodes from one column ``, followed by `` rows of a projection of `(i64, String)` cannot be decoded as `User` `` | the struct needs its columns: use `select_all()`, or decode a tuple |

A value can never be written into the SQL text, and an identifier can never be a parameter, so there is no compile-time or run-time path to SQL injection through the builder. Only [`raw`](crate::Elephant::raw) takes SQL text: bind values there with `.bind(..)`.
