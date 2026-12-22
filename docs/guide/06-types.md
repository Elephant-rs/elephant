# Types

Every column has a Rust type, and that type decides the PostgreSQL type, what you can compare it with, and what you get back.

## Mapping

| Rust | PostgreSQL | Feature |
|---|---|---|
| `bool` | `boolean` | - |
| `i16` / `i32` / `i64` | `smallint` / `integer` / `bigint` | - |
| `f32` / `f64` | `real` / `double precision` | - |
| `String` | `text` (also decodes `varchar`, `char`, `name`) | - |
| `Vec<u8>` | `bytea` | - |
| [`Interval`](crate::Interval) | `interval` | - |
| `Vec<T>` | one-dimensional `T[]` | - |
| `#[derive(PgEnum)]` enum | a PostgreSQL `ENUM` type | `derive` |
| `uuid::Uuid` | `uuid` | `uuid` |
| `chrono::NaiveDate` | `date` | `chrono` |
| `chrono::NaiveTime` | `time` | `chrono` |
| `chrono::NaiveDateTime` | `timestamp` | `chrono` |
| `chrono::DateTime<Utc>` | `timestamptz` | `chrono` |
| `rust_decimal::Decimal` | `numeric` | `rust_decimal` |
| `serde_json::Value` | `jsonb` (also decodes `json`) | `serde_json` |
| [`Json<T>`](crate::Json) | `jsonb`, as your own `Serialize`/`Deserialize` type | `serde_json` |
| `Option<T>` | `T`, nullable | - |

Unsigned integers have no PostgreSQL type, so `u32` or `u64` fields do not compile. Use the signed type with the range you need.

## `NULL` is `Option`

A column that can be `NULL` is `Column<Option<T>>`. Decoding a `NULL` into a non-`Option` type is a [`DecodeError::UnexpectedNull`](crate::DecodeError::UnexpectedNull), never a default value. Expressions that can produce `NULL` (`.end()` of a `CASE` without `ELSE`, a scalar subquery, `lag`, `nullif`, a JSON lookup) have an `Option` type too.

## Dates and times

```rust
use chrono::{DateTime, NaiveDate, Utc};
use elephant::{Elephant, Table, now};

#[derive(Table)]
#[table(name = "events")]
pub struct Event {
    pub id: uuid::Uuid,
    pub happened_at: DateTime<Utc>,
    pub day: NaiveDate,
}

let since = DateTime::<Utc>::from_timestamp(1_767_225_600, 0).unwrap();
let recent = Elephant::new()
    .select(Event::id)
    .from(Event::table())
    .where_(Event::happened_at.gte(since).and(Event::happened_at.lt(now())));
assert!(recent.to_sql().unwrap().sql.ends_with(r#""events"."happened_at" < now()"#));
```

Use `timestamptz` and `DateTime<Utc>` for moments in time. `timestamp` / `NaiveDateTime` has no time zone and means whatever your application decides.

## JSON

With `serde_json`, use `serde_json::Value` for free-form documents or `Json<T>` for your own types:

```rust
use elephant::{Elephant, Json, Table};
use serde::{Deserialize, Serialize};

// Json<T> fields of a #[derive(Table)] struct need T: Clone.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Settings {
    pub theme: String,
    pub beta: bool,
}

#[derive(Table)]
#[table(name = "profiles")]
pub struct Profile {
    pub id: i64,
    pub settings: Json<Settings>,
    pub extra: Option<serde_json::Value>,
}

let sql = Elephant::new();
let save = sql
    .update(Profile::table())
    .set(Profile::settings.set(Json(Settings { theme: "dark".into(), beta: true })))
    .where_(Profile::id.eq(7));

let dark = sql
    .select(Profile::id)
    .from(Profile::table())
    .where_(
        Profile::settings.get_text("theme").eq("dark")
            .and(Profile::extra.has_key("beta"))
            .and(Profile::extra.contains(serde_json::json!({ "beta": true }))),
    );
assert_eq!(
    dark.to_sql().unwrap().sql,
    r#"SELECT "profiles"."id" FROM "profiles" WHERE ("profiles"."settings" ->> $1) = $2 AND "profiles"."extra" ? $3 AND "profiles"."extra" @> $4"#
);
# let _ = save;
```

| Method | SQL | Type |
|---|---|---|
| `.get(key)` / `.get(index)` | `->` | `Option<serde_json::Value>` |
| `.get_text(key)` | `->>` | `Option<String>` |
| `.path(["a", "b"])` / `.path_text(..)` | `#>` / `#>>` | as above |
| `.contains(v)` / `.contained_by(v)` | `@>` / `<@` | `bool` |
| `.has_key(k)` / `.has_any_key(ks)` / `.has_all_keys(ks)` | `?` / `?\|` / `?&` | `bool` |

The operand of `.contains` has the column's type: `serde_json::Value` for a `Value` column, `Json<T>` for a `Json<T>` column. For partial matches on typed documents, a `serde_json::Value` column is the more flexible choice.

[`jsonb_build_object()`](crate::jsonb_build_object) and [`jsonb_agg`](crate::jsonb_agg) build JSON in the query.

## Arrays

`Vec<T>` maps to `T[]` for `bool`, the integer and float types, `String`, `Vec<u8>`, and with features `Uuid`, the `chrono` types, `Decimal` and JSON. Elements can be `Option<T>` for arrays with `NULL`s.

```rust
use elephant::{Elephant, Table};

#[derive(Table)]
#[table(name = "articles")]
pub struct Article {
    pub id: i64,
    pub tags: Vec<String>,
}

// One array parameter, however many ids: the SQL text stays the same,
// so the prepared statement is reused.
let ids = vec![1_i64, 2, 3];
let some = Elephant::new()
    .select(Article::tags)
    .from(Article::table())
    .where_(Article::id.eq_any(ids));
assert!(some.to_sql().unwrap().sql.ends_with(r#""articles"."id" = ANY ($1)"#));
```

Prefer `.eq_any(vec)` to `.in_(vec)` for lists of variable length: `IN` writes one parameter per item.

## Intervals

[`Interval`](crate::Interval) keeps months, days and microseconds apart, as PostgreSQL does, because a month has no fixed number of days:

```rust
use elephant::Interval;

let a_month_and_a_half_day = Interval::new(1, 0, 12 * 60 * 60 * 1_000_000);
# assert_eq!(a_month_and_a_half_day.months, 1);
```

## Other PostgreSQL types

A type without a mapping (`inet`, `point`, ranges, ...) can be cast in SQL to one that has one, for example with raw SQL: `SELECT address::text FROM hosts`. [`Row::get`](crate::Row::get) checks the type and returns an error when it does not match.
