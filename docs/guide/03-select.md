# Select

Every example on this page uses these two tables:

```rust
use elephant::Table;

#[derive(Debug, Table)]
#[table(name = "users")]
pub struct User {
    #[column(primary_key, identity)]
    pub id: i64,
    pub name: String,
    pub email: String,
    pub age: i32,
    pub team: Option<String>,
}

#[derive(Debug, Table)]
#[table(name = "posts")]
pub struct Post {
    #[column(primary_key, identity)]
    pub id: i64,
    #[column(references = "users.id")]
    pub author_id: i64,
    pub title: String,
    pub score: f64,
    pub published: bool,
}
```

## What you select is what you get

The projection decides the row type:

| Projection | Row type of `.all` / `.one` |
|---|---|
| `.select(User::name)` | `String` |
| `.select((User::id, User::name))` | `(i64, String)` (up to 12 items) |
| `.select(count_all())` | `i64` |
| `.select_all()` | [`Row`](crate::Row), or any `FromRow` type with `.all_as::<T, _>(..)` |

```rust,no_run
# use elephant::{Database, Elephant, Table};
# #[derive(Debug, Table)] #[table(name = "users")]
# pub struct User { #[column(primary_key, identity)] pub id: i64, pub name: String, pub email: String, pub age: i32, pub team: Option<String> }
# async fn example(db: &Database) -> Result<(), elephant::Error> {
let sql = Elephant::new();

let names: Vec<String> = sql.select(User::name).from(User::table()).all(db).await?;
let pairs: Vec<(i64, String)> = sql.select((User::id, User::name)).from(User::table()).all(db).await?;
let users: Vec<User> = sql.select_all().from(User::table()).all_as(db).await?;
# Ok(()) }
```

The annotations are optional: the compiler infers them. Writing a wrong one (`Vec<i32>` for `User::name`) does not compile.

## Filtering: `where_`

`where` is a Rust keyword, so the method is `where_`. Build predicates from columns:

| Method | SQL |
|---|---|
| `.eq(v)` `.ne(v)` | `=` `<>` |
| `.gt(v)` `.gte(v)` `.lt(v)` `.lte(v)` | `>` `>=` `<` `<=` |
| `.between(a, b)` | `BETWEEN a AND b` |
| `.in_([a, b])` / `.in_subquery(q)` | `IN (...)` |
| `.eq_any(vec)` / `.ne_all(vec)` | `= ANY ($1)` / `<> ALL ($1)` (one array parameter) |
| `.is_null()` `.is_not_null()` | `IS NULL` `IS NOT NULL` |
| `.is_distinct_from(v)` `.is_not_distinct_from(v)` | null-safe comparison |
| `.like(p)` `.ilike(p)` | `LIKE` `ILIKE` (text columns) |
| `a.and(b)` `a.or(b)` `!a` | `AND` `OR` `NOT` |

The operand of a comparison is a value of the column's type, another column, or an expression:

```rust
# use elephant::{Elephant, Table};
# #[derive(Debug, Table)] #[table(name = "users")]
# pub struct User { #[column(primary_key, identity)] pub id: i64, pub name: String, pub email: String, pub age: i32, pub team: Option<String> }
let query = Elephant::new()
    .select(User::name)
    .from(User::table())
    .where_(
        User::age.between(18, 65)
            .and(User::name.ilike("a%").or(User::team.eq("core")))
            .and(!User::email.like("%@example.com")),
    );

assert_eq!(
    query.to_sql().unwrap().sql,
    r#"SELECT "users"."name" FROM "users" WHERE "users"."age" BETWEEN $1 AND $2 AND ("users"."name" ILIKE $3 OR "users"."team" = $4) AND NOT "users"."email" LIKE $5"#
);
```

Elephant adds parentheses where precedence needs them. `User::team` is an `Option<String>` column, and `.eq("core")` still accepts a plain value.

Type mismatches are compile errors:

```rust,compile_fail
# use elephant::{Elephant, Table};
# #[derive(Table)] #[table(name = "users")]
# pub struct User { pub age: i32 }
let _ = User::age.eq("eighteen"); // `age` is an i32
```

### Optional filters

A query is a value, so you can build it step by step:

```rust
# use elephant::{Elephant, Table};
# #[derive(Debug, Table)] #[table(name = "users")]
# pub struct User { #[column(primary_key, identity)] pub id: i64, pub name: String, pub email: String, pub age: i32, pub team: Option<String> }
fn search(name: Option<&str>, min_age: Option<i32>) -> elephant::SelectQuery<(i64, String)> {
    let mut filter = User::id.is_not_null();
    if let Some(name) = name {
        filter = filter.and(User::name.ilike(format!("%{name}%")));
    }
    if let Some(age) = min_age {
        filter = filter.and(User::age.gte(age));
    }
    Elephant::new()
        .select((User::id, User::name))
        .from(User::table())
        .where_(filter)
}
# assert!(search(Some("an"), None).to_sql().unwrap().sql.contains("ILIKE $1"));
```

## Ordering and paging

```rust
# use elephant::{Elephant, Table};
# #[derive(Debug, Table)] #[table(name = "users")]
# pub struct User { #[column(primary_key, identity)] pub id: i64, pub name: String, pub email: String, pub age: i32, pub team: Option<String> }
let page = Elephant::new()
    .select((User::id, User::name))
    .from(User::table())
    .order_by((User::team.asc().nulls_last(), User::name.asc()))
    .limit(20)
    .offset(40);
assert!(page.to_sql().unwrap().sql.ends_with(
    r#"ORDER BY "users"."team" ASC NULLS LAST, "users"."name" ASC LIMIT 20 OFFSET 40"#
));
```

`.distinct()` and `.distinct_on(..)` give `SELECT DISTINCT` and `SELECT DISTINCT ON (...)`.

## Joins

`inner_join`, `left_join`, `right_join` and `full_join` take a table and an `ON` predicate; `cross_join` takes only the table. `inner_join_using` and `left_join_using` take a list of columns for `USING (...)`.

```rust,no_run
# use elephant::{Database, Elephant, Table};
# #[derive(Debug, Table)] #[table(name = "users")]
# pub struct User { #[column(primary_key, identity)] pub id: i64, pub name: String, pub email: String, pub age: i32, pub team: Option<String> }
# #[derive(Debug, Table)] #[table(name = "posts")]
# pub struct Post { #[column(primary_key, identity)] pub id: i64, pub author_id: i64, pub title: String, pub score: f64, pub published: bool }
# async fn example(db: &Database) -> Result<(), elephant::Error> {
// Users without posts. After a LEFT JOIN the joined columns can be NULL:
// decode them as Option<T>.
let lonely: Vec<(String, Option<i64>)> = Elephant::new()
    .select((User::name, Post::id))
    .from(User::table())
    .left_join(Post::table(), Post::author_id.eq(User::id))
    .where_(Post::id.is_null())
    .all_as(db)
    .await?;
# Ok(()) }
```

Elephant does not guess join conditions from foreign keys: the `ON` is always written.

## Aggregates and `GROUP BY`

Aggregates: [`count`](crate::count), [`count_all`](crate::count_all), [`sum`](crate::sum), [`avg`](crate::avg), [`min`](crate::min), [`max`](crate::max), [`string_agg`](crate::string_agg), [`array_agg`](crate::array_agg), [`bool_and`](crate::bool_and), [`bool_or`](crate::bool_or). Their result types follow PostgreSQL: `count` is `i64`, `sum` of an `i32` is an `i64`, and `avg` of an integer is a `numeric` (with the `rust_decimal` feature). Over zero rows, `SUM`, `AVG`, `MIN` and `MAX` return `NULL`: decode them with `.one_as::<Option<_>, _>(..)`.

```rust
# use elephant::{Elephant, Table, count, max};
# #[derive(Debug, Table)] #[table(name = "users")]
# pub struct User { #[column(primary_key, identity)] pub id: i64, pub name: String, pub email: String, pub age: i32, pub team: Option<String> }
# #[derive(Debug, Table)] #[table(name = "posts")]
# pub struct Post { #[column(primary_key, identity)] pub id: i64, pub author_id: i64, pub title: String, pub score: f64, pub published: bool }
let prolific = Elephant::new()
    .select((User::name, count(Post::id).alias("posts"), max(Post::score)))
    .from(User::table())
    .inner_join(Post::table(), Post::author_id.eq(User::id))
    .where_(Post::published.eq(true))
    .group_by((User::id, User::name))
    .having(count(Post::id).gt(10))
    .order_by(count(Post::id).desc());

assert_eq!(
    prolific.to_sql().unwrap().sql,
    r#"SELECT "users"."name", COUNT("posts"."id") AS "posts", MAX("posts"."score") FROM "users" INNER JOIN "posts" ON "posts"."author_id" = "users"."id" WHERE "posts"."published" = $1 GROUP BY "users"."id", "users"."name" HAVING COUNT("posts"."id") > $2 ORDER BY COUNT("posts"."id") DESC"#
);
```

`count(Post::id).filter(Post::published.eq(true))` gives `COUNT(...) FILTER (WHERE ...)`.

## Expressions and functions

Columns support arithmetic (`add`, `sub`, `mul`, `div`, `rem`), text concatenation (`concat`) and casts (`cast::<T>()`). Functions: [`coalesce`](crate::coalesce), [`nullif`](crate::nullif), [`greatest`](crate::greatest), [`least`](crate::least), [`lower`](crate::lower), [`upper`](crate::upper), [`trim`](crate::trim), [`length`](crate::length), and with `chrono`, [`now`](crate::now) and [`current_date`](crate::current_date).

```rust
# use elephant::{Elephant, Table, case_when, coalesce, upper};
# #[derive(Debug, Table)] #[table(name = "users")]
# pub struct User { #[column(primary_key, identity)] pub id: i64, pub name: String, pub email: String, pub age: i32, pub team: Option<String> }
let query = Elephant::new()
    .select((
        upper(coalesce(User::team, "none")),
        User::age.add(1).cast::<i64>(),
        case_when::<String, _>(User::age.lt(18), "minor").otherwise("adult"),
    ))
    .from(User::table());
assert_eq!(
    query.to_sql().unwrap().sql,
    r#"SELECT upper(COALESCE("users"."team", $1)), CAST("users"."age" + $2 AS bigint), CASE WHEN "users"."age" < $3 THEN $4 ELSE $5 END FROM "users""#
);
```

`case_when(..).otherwise(v)` has the branch type; `.end()` without `otherwise` is nullable, because PostgreSQL returns `NULL` when no branch matches.

## Subqueries

```rust
# use elephant::{Elephant, Expression, Table, exists, max};
# #[derive(Debug, Table)] #[table(name = "users")]
# pub struct User { #[column(primary_key, identity)] pub id: i64, pub name: String, pub email: String, pub age: i32, pub team: Option<String> }
# #[derive(Debug, Table)] #[table(name = "posts")]
# pub struct Post { #[column(primary_key, identity)] pub id: i64, pub author_id: i64, pub title: String, pub score: f64, pub published: bool }
let sql = Elephant::new();

// EXISTS (correlated)
let has_posts = exists(sql.select(Post::id).from(Post::table()).where_(Post::author_id.eq(User::id)));

// IN (subquery): the subquery must select the same type
let authors = User::id.in_subquery(sql.select(Post::author_id).from(Post::table()));

// A scalar subquery is an expression; it is nullable (no row gives NULL)
let best: Expression<Option<f64>> = sql
    .select(max(Post::score))
    .from(Post::table())
    .where_(Post::author_id.eq(User::id))
    .scalar();

let query = sql.select((User::name, best)).from(User::table()).where_(has_posts.and(authors));
# assert!(query.to_sql().unwrap().sql.contains("EXISTS (SELECT"));
```

A query used as a table (`FROM (SELECT ...) AS t`) is `.alias("t")`; its columns come from `.columns()`, and `.lateral()` makes it `LATERAL`. Alias computed items (`count_all().alias("posts")`) to give their columns a name; otherwise they are named `column1`, `column2`, ...:

```rust
# use elephant::{Elephant, Table, count_all};
# #[derive(Debug, Table)] #[table(name = "posts")]
# pub struct Post { #[column(primary_key, identity)] pub id: i64, pub author_id: i64, pub title: String, pub score: f64, pub published: bool }
let sql = Elephant::new();
let per_author = sql
    .select((Post::author_id, count_all().alias("posts")))
    .from(Post::table())
    .group_by(Post::author_id)
    .alias("per_author");
let (author, posts) = per_author.columns();

let query = sql.select((&author, &posts)).from(per_author).where_(posts.gt(5));
assert_eq!(
    query.to_sql().unwrap().sql,
    r#"SELECT "per_author"."author_id", "per_author"."posts" FROM (SELECT "posts"."author_id", COUNT(*) AS "posts" FROM "posts" GROUP BY "posts"."author_id") AS "per_author" ("author_id", "posts") WHERE "per_author"."posts" > $1"#
);
```

## CTEs: `WITH`

A [`Cte`](crate::Cte) names a query. Its columns come from `.columns()`; attach it with `.with(&cte)` and select from it with `.from(&cte)`:

```rust
# use elephant::{Cte, Elephant, Table};
# #[derive(Debug, Table)] #[table(name = "users")]
# pub struct User { #[column(primary_key, identity)] pub id: i64, pub name: String, pub email: String, pub age: i32, pub team: Option<String> }
let sql = Elephant::new();
let adults = Cte::new(
    "adults",
    sql.select((User::id, User::name)).from(User::table()).where_(User::age.gte(18)),
);
let (_, name) = adults.columns();

let query = sql.select(&name).with(&adults).from(&adults).order_by(name.asc());
assert_eq!(
    query.to_sql().unwrap().sql,
    r#"WITH "adults" ("id", "name") AS (SELECT "users"."id", "users"."name" FROM "users" WHERE "users"."age" >= $1) SELECT "adults"."name" FROM "adults" ORDER BY "adults"."name" ASC"#
);
```

`Cte::recursive(name, base, |cte| step)` writes `WITH RECURSIVE ... UNION ALL ...`, for trees and graphs. An `INSERT`, `UPDATE` or `DELETE` with `RETURNING` can also be a CTE.

## Window functions

[`row_number`](crate::row_number), [`rank`](crate::rank), [`dense_rank`](crate::dense_rank), [`lag`](crate::lag), [`lead`](crate::lead), [`first_value`](crate::first_value), [`last_value`](crate::last_value), and any aggregate, with `.over(Window)`:

```rust
# use elephant::{Elephant, Table, Window, row_number, sum};
# #[derive(Debug, Table)] #[table(name = "posts")]
# pub struct Post { #[column(primary_key, identity)] pub id: i64, pub author_id: i64, pub title: String, pub score: f64, pub published: bool }
let by_author = Window::new().partition_by(Post::author_id).order_by(Post::score.desc());
let query = Elephant::new()
    .select((
        Post::title,
        row_number().over(by_author.clone()),
        sum(Post::score).over(Window::new().partition_by(Post::author_id)),
    ))
    .from(Post::table());
assert_eq!(
    query.to_sql().unwrap().sql,
    r#"SELECT "posts"."title", row_number() OVER (PARTITION BY "posts"."author_id" ORDER BY "posts"."score" DESC), SUM("posts"."score") OVER (PARTITION BY "posts"."author_id") FROM "posts""#
);
```

## Set operations

`.union(q)`, `.union_all(q)`, `.intersect(q)` and `.except(q)` combine queries with the same row type.

## Row locking

`.for_update()`, `.for_no_key_update()`, `.for_share()` and `.for_key_share()`, refined with `.of(&table)`, `.nowait()` or `.skip_locked()`. Run them inside a [transaction](crate::guide::execution). A job queue:

```rust
# use elephant::{Column, Elephant, Table};
let jobs = Table::new("jobs");
let id: Column<i64> = jobs.column("id");
let done: Column<bool> = jobs.column("done");

let next = Elephant::new()
    .select(&id)
    .from(jobs.clone())
    .where_(done.eq(false))
    .order_by(id.asc())
    .limit(1)
    .for_update()
    .skip_locked();
assert!(next.to_sql().unwrap().sql.ends_with("LIMIT 1 FOR UPDATE SKIP LOCKED"));
```

## When the builder is not enough

`Elephant::new().raw(sql)` runs any SQL, with `.bind(value)` for each `$n` parameter. See [Execution](crate::guide::execution#raw-sql).
