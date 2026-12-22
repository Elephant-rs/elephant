# Mutations

`INSERT`, `UPDATE` and `DELETE`. Examples use this table:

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
    pub active: bool,
    pub logins: i32,
}
```

Run a mutation with `.execute(&db)` for the number of affected rows, or add `RETURNING` and fetch rows with `.one`, `.all` or `.optional`.

## Insert

Assignments are `column.set(value)`; several go in a tuple:

```rust
# use elephant::{Elephant, Table};
# #[derive(Debug, Table)] #[table(name = "users")]
# pub struct User { #[column(primary_key, identity)] pub id: i64, pub name: String, #[column(unique)] pub email: String, pub active: bool, pub logins: i32 }
let insert = Elephant::new()
    .insert_into(User::table())
    .values((User::name.set("Ana"), User::email.set("ana@example.com"), User::active.set(true)));
assert_eq!(
    insert.to_sql().unwrap().sql,
    r#"INSERT INTO "users" ("name", "email", "active") VALUES ($1, $2, $3)"#
);
```

Columns you leave out take their database default. `.set` checks the type: `User::active.set("yes")` does not compile.

| Form | SQL |
|---|---|
| `.values((a.set(1), b.set(2)))` | one row |
| `.values_many([(a.set(1), b.set(2)), (a.set(3), b.set(4))])` | several rows; each assigns the same columns |
| `.value(&row)` | one row from a struct that derives `Table` |
| `.values_from(&rows)` | several rows from structs |
| `.default_values()` | `DEFAULT VALUES` |
| `.columns((a, b)).select(query)` | `INSERT ... SELECT` |

Inserting a struct:

```rust,no_run
# use elephant::{Database, Elephant, Table};
#[derive(Table)]
#[table(name = "users")]
pub struct NewUser {
    pub name: String,
    pub email: String,
    pub active: bool,
}

# async fn example(db: &Database) -> Result<(), elephant::Error> {
let rows = vec![
    NewUser { name: "Ana".into(), email: "ana@example.com".into(), active: true },
    NewUser { name: "Bia".into(), email: "bia@example.com".into(), active: false },
];
let inserted: u64 = Elephant::new()
    .insert_into(NewUser::table())
    .values_from(&rows)
    .execute(db)
    .await?;
# Ok(()) }
```

For many thousands of rows, `COPY` is faster; see [Connections](crate::guide::connections#copy).

## Upsert: `ON CONFLICT`

```rust
# use elephant::{Elephant, Table, excluded};
# #[derive(Debug, Table)] #[table(name = "users")]
# pub struct User { #[column(primary_key, identity)] pub id: i64, pub name: String, #[column(unique)] pub email: String, pub active: bool, pub logins: i32 }
let upsert = Elephant::new()
    .insert_into(User::table())
    .values((User::name.set("Ana"), User::email.set("ana@example.com"), User::logins.set(1)))
    .on_conflict(&User::email)
    .do_update((
        User::name.set(excluded(&User::name)),
        User::logins.set(User::logins.add(1)),
    ))
    .returning(User::id);

assert_eq!(
    upsert.to_sql().unwrap().sql,
    r#"INSERT INTO "users" ("name", "email", "logins") VALUES ($1, $2, $3) ON CONFLICT ("email") DO UPDATE SET "name" = EXCLUDED."name", "logins" = "users"."logins" + $4 RETURNING "users"."id""#
);
```

- `.on_conflict(cols).do_nothing()` or `.on_conflict_do_nothing()`: skip conflicting rows.
- `.on_conflict_on_constraint("name")`: name the constraint instead of the columns.
- `.do_update_where(assignments, predicate)`: update only when the predicate holds.
- [`excluded(&column)`](crate::excluded) is the value that was proposed for insertion.
- The conflict target takes column references: `.on_conflict(&User::email)` or `.on_conflict((&User::org, &User::email))`.

## Update

`UPDATE` needs a `WHERE`. Without one, the query has no `.execute` and does not compile; to change every row, say so with `.all_rows()`:

```rust
# use elephant::{Elephant, Table};
# #[derive(Debug, Table)] #[table(name = "users")]
# pub struct User { #[column(primary_key, identity)] pub id: i64, pub name: String, #[column(unique)] pub email: String, pub active: bool, pub logins: i32 }
let sql = Elephant::new();

let deactivate = sql
    .update(User::table())
    .set((User::active.set(false), User::logins.set(0)))
    .where_(User::email.like("%@old-domain.com"))
    .returning((User::id, User::email));
assert_eq!(
    deactivate.to_sql().unwrap().sql,
    r#"UPDATE "users" SET "active" = $1, "logins" = $2 WHERE "users"."email" LIKE $3 RETURNING "users"."id", "users"."email""#
);

let reset_all = sql.update(User::table()).set(User::logins.set(0)).all_rows();
assert_eq!(reset_all.to_sql().unwrap().sql, r#"UPDATE "users" SET "logins" = $1"#);
```

```rust,compile_fail
# use elephant::{Database, Elephant, Table};
# #[derive(Table)] #[table(name = "users")]
# pub struct User { pub logins: i32 }
# async fn example(db: &Database) {
// No WHERE and no all_rows(): there is no `execute` to call.
Elephant::new().update(User::table()).set(User::logins.set(0)).execute(db).await;
# }
```

`.from(table)` adds `UPDATE ... FROM` to update from another table's rows.

## Delete

The same rule: `.where_(..)` or `.all_rows()`.

```rust
# use elephant::{Elephant, Table};
# #[derive(Debug, Table)] #[table(name = "users")]
# pub struct User { #[column(primary_key, identity)] pub id: i64, pub name: String, #[column(unique)] pub email: String, pub active: bool, pub logins: i32 }
let delete = Elephant::new()
    .delete_from(User::table())
    .where_(User::active.eq(false).and(User::logins.eq(0)))
    .returning(User::id);
assert_eq!(
    delete.to_sql().unwrap().sql,
    r#"DELETE FROM "users" WHERE "users"."active" = $1 AND "users"."logins" = $2 RETURNING "users"."id""#
);
```

`.using(table)` adds `DELETE ... USING` to filter by another table.

## `RETURNING`

`.returning(projection)` works like a `SELECT` projection, and `.returning_all()` returns every column. The row type follows the projection:

```rust,no_run
# use elephant::{Database, Elephant, Table};
# #[derive(Debug, Table)] #[table(name = "users")]
# pub struct User { #[column(primary_key, identity)] pub id: i64, pub name: String, #[column(unique)] pub email: String, pub active: bool, pub logins: i32 }
# async fn example(db: &Database) -> Result<(), elephant::Error> {
let sql = Elephant::new();
let id: i64 = sql
    .insert_into(User::table())
    .values((User::name.set("Ana"), User::email.set("ana@example.com")))
    .returning(User::id)
    .one(db)
    .await?;

let removed: Vec<User> = sql
    .delete_from(User::table())
    .where_(User::active.eq(false))
    .returning_all()
    .all_as(db)
    .await?;
# Ok(()) }
```

Without `RETURNING`, a mutation only has `.execute`, which returns the number of affected rows.
