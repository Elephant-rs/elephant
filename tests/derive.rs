//! `#[derive(Table)]`: generated columns, metadata, inserts and row mapping.

use elephant::{
    Column, Database, Elephant, ForeignKey, PoolOptions, SqlType, Table, TableSchema, Value, count,
};

/// A user, as stored in the `users` table.
#[derive(Table, Debug, Clone, PartialEq)]
#[table(name = "users")]
pub struct User {
    #[column(primary_key, default)]
    pub id: i32,
    pub name: String,
    #[column(name = "email_address")]
    pub email: String,
    pub active: bool,
    pub age: i32,
    pub created_at: i64,
    pub deleted_at: Option<i64>,
    #[column(skip)]
    pub cached_score: u64,
}

#[derive(Table)]
#[table(name = "posts")]
pub struct Post {
    #[column(primary_key)]
    pub id: i32,
    #[column(references = "users.id")]
    pub user_id: i32,
    pub title: String,
}

/// Inserts into `users`, leaving `id` to its database default.
#[derive(Table)]
#[table(name = "users")]
pub struct NewUser {
    pub name: String,
    #[column(name = "email_address")]
    pub email: String,
    pub active: bool,
    pub age: i32,
    pub created_at: i64,
    pub deleted_at: Option<i64>,
}

#[derive(Table)]
#[table(schema = "audit", name = "odd\"table")]
struct Odd {
    #[column(name = "odd\"column", references = "auth.accounts.id")]
    r#type: Option<String>,
}

#[test]
fn the_milestone_02_query_written_with_derived_tables() {
    let db = Elephant::new();
    let query = db
        .select((User::id, User::name, count(Post::id).alias("post_count")))
        .from(User::table())
        .left_join(Post::table(), Post::user_id.eq(User::id))
        .where_(User::active.eq(true).and(User::age.gte(18)))
        .group_by((User::id, User::name))
        .having(count(Post::id).gt(2))
        .order_by(User::created_at.desc())
        .limit(20);

    let compiled = query.to_sql().expect("compile");
    assert_eq!(
        compiled.sql,
        concat!(
            "SELECT \"users\".\"id\", \"users\".\"name\", COUNT(\"posts\".\"id\") AS \"post_count\"",
            " FROM \"users\"",
            " LEFT JOIN \"posts\" ON \"posts\".\"user_id\" = \"users\".\"id\"",
            " WHERE \"users\".\"active\" = $1 AND \"users\".\"age\" >= $2",
            " GROUP BY \"users\".\"id\", \"users\".\"name\"",
            " HAVING COUNT(\"posts\".\"id\") > $3",
            " ORDER BY \"users\".\"created_at\" DESC",
            " LIMIT 20",
        )
    );
    assert_eq!(
        compiled.parameters,
        vec![Value::Bool(true), Value::Int4(18), Value::Int8(2)]
    );
}

#[test]
fn derived_columns_are_the_same_type_as_manual_columns() {
    let manual: Column<i32> = Table::new("users").column("id");
    let derived: Column<i32> = User::id;
    assert_eq!(manual.table(), derived.table());
    assert_eq!(manual.name(), derived.name());

    let mixed = Elephant::new()
        .select(&manual)
        .from(User::table())
        .where_(User::deleted_at.is_null().and(manual.eq(User::id)));
    assert_eq!(
        mixed.to_sql().expect("compile").sql,
        "SELECT \"users\".\"id\" FROM \"users\" \
         WHERE \"users\".\"deleted_at\" IS NULL AND \"users\".\"id\" = \"users\".\"id\""
    );
}

#[test]
fn column_metadata() {
    let columns = User::columns();
    let names: Vec<&str> = columns
        .iter()
        .map(|column| column.name().as_str())
        .collect();
    assert_eq!(
        names,
        [
            "id",
            "name",
            "email_address",
            "active",
            "age",
            "created_at",
            "deleted_at"
        ]
    );

    let id = &columns[0];
    assert_eq!(id.sql_type(), SqlType::Integer);
    assert!(id.is_primary_key());
    assert!(id.has_default());
    assert!(!id.is_nullable());

    let deleted_at = &columns[6];
    assert_eq!(deleted_at.sql_type(), SqlType::BigInt);
    assert!(deleted_at.is_nullable());
    assert!(!deleted_at.is_primary_key());

    assert_eq!(User::email.name().as_str(), "email_address");
    assert_eq!(<User as TableSchema>::table(), User::table());
}

#[test]
fn foreign_keys_are_metadata() {
    assert_eq!(
        Post::user_id.foreign_key(),
        Some(&ForeignKey::new(None::<String>, "users", "id"))
    );
    assert_eq!(Post::id.foreign_key(), None);
    let odd = Odd::columns();
    let foreign_key = odd[0].foreign_key().expect("a foreign key");
    assert_eq!(
        foreign_key.schema().map(|schema| schema.as_str()),
        Some("auth")
    );
    assert_eq!(foreign_key.table().as_str(), "accounts");
}

#[test]
fn identifiers_from_attributes_are_escaped() {
    let query = Elephant::new()
        .select(Odd::r#type)
        .from(Odd::table())
        .where_(Odd::r#type.eq("x"));
    let compiled = query.to_sql().expect("compile");
    assert_eq!(
        compiled.sql,
        "SELECT \"audit\".\"odd\"\"table\".\"odd\"\"column\" FROM \"audit\".\"odd\"\"table\" \
         WHERE \"audit\".\"odd\"\"table\".\"odd\"\"column\" = $1"
    );
    assert_eq!(compiled.parameters, vec![Value::Text("x".to_owned())]);
    assert_eq!(Odd::columns()[0].name().as_str(), "odd\"column");
}

fn new_user(name: &str) -> NewUser {
    NewUser {
        name: name.to_owned(),
        email: format!("{name}@example.com"),
        active: true,
        age: 30,
        created_at: 1_700_000_000,
        deleted_at: None,
    }
}

#[test]
fn insert_from_a_struct_with_and_without_default_columns() {
    let db = Elephant::new();
    let dedicated = db.insert_into(User::table()).value(&new_user("ana"));
    let compiled = dedicated.to_sql().expect("compile");
    assert_eq!(
        compiled.sql,
        "INSERT INTO \"users\" (\"name\", \"email_address\", \"active\", \"age\", \
         \"created_at\", \"deleted_at\") VALUES ($1, $2, $3, $4, $5, $6)"
    );
    assert_eq!(
        compiled.parameters,
        vec![
            Value::Text("ana".to_owned()),
            Value::Text("ana@example.com".to_owned()),
            Value::Bool(true),
            Value::Int4(30),
            Value::Int8(1_700_000_000),
            Value::Null
        ]
    );

    let full = User {
        id: 7,
        name: "bia".to_owned(),
        email: "bia@example.com".to_owned(),
        active: false,
        age: 41,
        created_at: 1,
        deleted_at: Some(2),
        cached_score: 99,
    };
    let compiled = db
        .insert_into(User::table())
        .values_from([&full, &full])
        .to_sql()
        .expect("compile");
    assert!(compiled.sql.starts_with(
        "INSERT INTO \"users\" (\"id\", \"name\", \"email_address\", \"active\", \"age\", \
         \"created_at\", \"deleted_at\") VALUES ($1, $2, $3, $4, $5, $6, $7), ($8"
    ));
    assert_eq!(compiled.parameters[0], Value::Int4(7));
    assert_eq!(compiled.parameters[6], Value::Int8(2));
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn rows_decode_into_derived_structs() {
    let url = std::env::var("ELEPHANT_TEST_DATABASE_URL")
        .expect("set ELEPHANT_TEST_DATABASE_URL to run PostgreSQL tests");
    let database = Database::connect(PoolOptions::new().max_connections(1), &url)
        .await
        .expect("connect");
    for sql in [
        "DROP SCHEMA IF EXISTS m06 CASCADE",
        "CREATE SCHEMA m06",
        "SET search_path TO m06",
    ] {
        Elephant::new()
            .raw(sql)
            .execute(&database)
            .await
            .expect(sql);
    }
    // `search_path` is per session; the pool has a single connection.
    Elephant::new()
        .raw(
            "CREATE TABLE users (id serial PRIMARY KEY, name text NOT NULL, \
             email_address text NOT NULL, active boolean NOT NULL, age integer NOT NULL, \
             created_at bigint NOT NULL, deleted_at bigint)",
        )
        .execute(&database)
        .await
        .expect("create table");

    let inserted: Vec<User> = Elephant::new()
        .insert_into(User::table())
        .values_from([&new_user("ana"), &new_user("bruno")])
        .returning_all()
        .all_as(&database)
        .await
        .expect("insert");
    assert_eq!(inserted.len(), 2);
    assert_eq!(inserted[0].id, 1);
    assert_eq!(inserted[0].cached_score, 0);

    let users: Vec<User> = Elephant::new()
        .select_all()
        .from(User::table())
        .order_by(User::id.asc())
        .all_as(&database)
        .await
        .expect("select");
    assert_eq!(users, inserted);
    assert_eq!(users[1].email, "bruno@example.com");
    assert_eq!(users[1].deleted_at, None);

    let missing_column = Elephant::new()
        .raw("SELECT id, name FROM users")
        .all_as::<User, _>(&database)
        .await;
    assert!(matches!(
        missing_column,
        Err(elephant::Error::Decode(
            elephant::DecodeError::ColumnNotFound { .. }
        ))
    ));
}
