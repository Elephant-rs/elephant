//! Driver tests against a real PostgreSQL server.
//!
//! Run with `scripts/test-postgres.sh start`, then
//! `ELEPHANT_TEST_DATABASE_URL=... cargo test -- --ignored`.
//! The authentication tests use the roles that script creates.

use elephant::{
    ConnectOptions, Connection, ConnectionError, DecodeError, Elephant, Error, Row, Table, Value,
    count,
};

fn database_url() -> String {
    std::env::var("ELEPHANT_TEST_DATABASE_URL")
        .expect("set ELEPHANT_TEST_DATABASE_URL to run PostgreSQL tests")
}

fn options() -> ConnectOptions {
    database_url().parse().expect("valid test database URL")
}

async fn connect() -> Connection {
    Connection::connect(&database_url())
        .await
        .expect("connect to the test database")
}

async fn run(connection: &mut Connection, sql: &str) {
    let query = Elephant::new().raw(sql).to_sql();
    connection.execute(&query).await.expect(sql);
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn connects_with_scram_sha_256() {
    let connection = connect().await;

    assert!(connection.server_parameter("server_version").is_some());
    assert_eq!(connection.server_parameter("client_encoding"), Some("UTF8"));
    connection.close().await.unwrap();
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn wrong_password_is_a_database_error_without_the_password() {
    let secret = "not-the-password-4c1d";
    let result = Connection::connect_with(&options().password(secret)).await;

    let Err(error) = result else {
        panic!("connected with a wrong password");
    };
    assert_eq!(
        error.as_database_error().map(|error| error.code()),
        Some("28P01")
    );
    assert!(!format!("{error} {error:?}").contains(secret));
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn missing_password_is_reported() {
    let without_password = ConnectOptions::new()
        .host(options_host())
        .port(options_port())
        .user("elephant")
        .database("elephant");

    let result = Connection::connect_with(&without_password).await;

    assert!(matches!(
        result,
        Err(Error::Connection(ConnectionError::PasswordRequired))
    ));
}

fn options_host() -> String {
    let url = database_url();
    let authority = url.split('@').nth(1).unwrap_or("127.0.0.1");
    authority
        .split(['/', ':'])
        .next()
        .unwrap_or("127.0.0.1")
        .to_owned()
}

fn options_port() -> u16 {
    let url = database_url();
    url.split('@')
        .nth(1)
        .and_then(|authority| authority.split('/').next())
        .and_then(|host_port| host_port.rsplit_once(':'))
        .and_then(|(_, port)| port.parse().ok())
        .unwrap_or(5432)
}

#[tokio::test]
#[ignore = "requires PostgreSQL and the roles from scripts/test-postgres.sh"]
async fn authenticates_with_md5_cleartext_and_trust() {
    for user in ["elephant_md5", "elephant_password", "elephant_trust"] {
        let options = options().user(user).database("elephant");
        let mut connection = Connection::connect_with(&options)
            .await
            .unwrap_or_else(|error| panic!("{user}: {error}"));

        let rows = connection
            .query(&Elephant::new().raw("SELECT current_user::text").to_sql())
            .await
            .unwrap();
        assert_eq!(rows[0].get::<String, _>(0).unwrap(), user);
    }
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn executes_the_query_builder_definition_of_done() {
    let mut connection = connect().await;
    run(
        &mut connection,
        "CREATE TEMP TABLE users (id int PRIMARY KEY, name text, active bool, age int, created_at bigint)",
    )
    .await;
    run(
        &mut connection,
        "CREATE TEMP TABLE posts (id int PRIMARY KEY, user_id int)",
    )
    .await;
    run(
        &mut connection,
        "INSERT INTO users VALUES (1, 'Ana', true, 30, 100), (2, 'Bruno', true, 17, 200), \
         (3, 'Carla', true, 40, 300), (4, 'Davi', false, 50, 400)",
    )
    .await;
    run(
        &mut connection,
        "INSERT INTO posts SELECT n, CASE WHEN n <= 3 THEN 1 WHEN n <= 8 THEN 3 ELSE 4 END \
         FROM generate_series(1, 12) AS n",
    )
    .await;

    let db = Elephant::new();
    let users = Table::new("users");
    let posts = Table::new("posts");
    let id = users.column::<i32>("id");
    let name = users.column::<String>("name");
    let active = users.column::<bool>("active");
    let age = users.column::<i32>("age");
    let created_at = users.column::<i64>("created_at");
    let post_id = posts.column::<i32>("id");
    let post_user_id = posts.column::<i32>("user_id");

    let query = db
        .select((&id, &name, count(&post_id).alias("post_count")))
        .from(users.clone())
        .left_join(posts.clone(), post_user_id.eq(&id))
        .where_(active.eq(true).and(age.gte(18)))
        .group_by((&id, &name))
        .having(count(&post_id).gt(2))
        .order_by(created_at.desc())
        .limit(20)
        .to_sql()
        .unwrap();

    let rows = connection.query(&query).await.unwrap();
    let decoded: Vec<(i32, String, i64)> = rows
        .iter()
        .map(|row| {
            (
                row.get(0).unwrap(),
                row.get(1).unwrap(),
                row.get("post_count").unwrap(),
            )
        })
        .collect();

    assert_eq!(
        decoded,
        vec![(3, "Carla".to_owned(), 5), (1, "Ana".to_owned(), 3)]
    );
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn round_trips_every_supported_type() {
    let mut connection = connect().await;
    let query = Elephant::new()
        .raw(
            "SELECT $1::bool, $2::int2, $3::int4, $4::int8, $5::float4, $6::float8, \
             $7::text, $8::bytea, $9::int4, $10::varchar, $11::float8",
        )
        .bind(true)
        .bind(i16::MIN)
        .bind(i32::MAX)
        .bind(i64::MIN)
        .bind(1.5_f32)
        .bind(0.1_f64)
        .bind("olá, it's \"quoted\" \\ text")
        .bind(vec![0_u8, 1, 0xfe, 0xff])
        .bind(None::<i32>)
        .bind("varchar")
        .bind(f64::NEG_INFINITY)
        .to_sql();

    let rows = connection.query(&query).await.unwrap();
    let row = &rows[0];

    assert!(row.get::<bool, _>(0).unwrap());
    assert_eq!(row.get::<i16, _>(1).unwrap(), i16::MIN);
    assert_eq!(row.get::<i32, _>(2).unwrap(), i32::MAX);
    assert_eq!(row.get::<i64, _>(3).unwrap(), i64::MIN);
    assert_eq!(row.get::<f32, _>(4).unwrap(), 1.5);
    assert_eq!(row.get::<f64, _>(5).unwrap(), 0.1);
    assert_eq!(
        row.get::<String, _>(6).unwrap(),
        "olá, it's \"quoted\" \\ text"
    );
    assert_eq!(row.get::<Vec<u8>, _>(7).unwrap(), vec![0, 1, 0xfe, 0xff]);
    assert_eq!(row.get::<Option<i32>, _>(8).unwrap(), None);
    assert_eq!(row.get::<String, _>(9).unwrap(), "varchar");
    assert_eq!(row.get::<f64, _>(10).unwrap(), f64::NEG_INFINITY);
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn decode_errors_carry_column_context() {
    let mut connection = connect().await;
    let rows = connection
        .query(
            &Elephant::new()
                .raw("SELECT 1 AS one, NULL::int4 AS nothing")
                .to_sql(),
        )
        .await
        .unwrap();

    assert_eq!(
        rows[0].get::<i64, _>("one"),
        Err(DecodeError::TypeMismatch {
            column: "one".to_owned(),
            rust_type: "i64",
            type_oid: 23
        })
    );
    assert_eq!(
        rows[0].get::<i32, _>("nothing"),
        Err(DecodeError::UnexpectedNull {
            column: "nothing".to_owned(),
            rust_type: "i32"
        })
    );
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn execute_returns_affected_rows() {
    let mut connection = connect().await;
    let db = Elephant::new();
    run(
        &mut connection,
        "CREATE TEMP TABLE items (id int, done bool)",
    )
    .await;

    let inserted = connection
        .execute(
            &db.raw("INSERT INTO items VALUES ($1, false), ($2, false), ($3, true)")
                .bind(1)
                .bind(2)
                .bind(3)
                .to_sql(),
        )
        .await
        .unwrap();
    let updated = connection
        .execute(
            &db.raw("UPDATE items SET done = $1 WHERE done = $2")
                .bind(true)
                .bind(false)
                .to_sql(),
        )
        .await
        .unwrap();
    let created = connection
        .execute(&db.raw("CREATE TEMP TABLE other (id int)").to_sql())
        .await
        .unwrap();

    assert_eq!(inserted, 3);
    assert_eq!(updated, 2);
    assert_eq!(created, 0);
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn constraint_violations_are_structured_and_the_connection_recovers() {
    let mut connection = connect().await;
    let db = Elephant::new();
    run(
        &mut connection,
        "CREATE TEMP TABLE accounts (email text CONSTRAINT accounts_email_key UNIQUE)",
    )
    .await;
    let insert = db
        .raw("INSERT INTO accounts VALUES ($1)")
        .bind("ana@example.com")
        .to_sql();
    connection.execute(&insert).await.unwrap();

    let error = connection.execute(&insert).await.unwrap_err();

    let database_error = error.as_database_error().expect("a database error");
    assert_eq!(database_error.code(), "23505");
    assert_eq!(database_error.severity(), "ERROR");
    assert_eq!(database_error.constraint(), Some("accounts_email_key"));
    assert_eq!(database_error.table(), Some("accounts"));

    let rows = connection
        .query(&db.raw("SELECT count(*) FROM accounts").to_sql())
        .await
        .unwrap();
    assert_eq!(rows[0].get::<i64, _>(0).unwrap(), 1);
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn syntax_errors_report_their_position() {
    let mut connection = connect().await;
    let error = connection
        .query(&Elephant::new().raw("SELECT * FORM users").to_sql())
        .await
        .unwrap_err();

    let database_error = error.as_database_error().expect("a database error");
    assert_eq!(database_error.code(), "42601");
    assert_eq!(database_error.position(), Some(10));
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn sql_looking_values_are_stored_literally() {
    let mut connection = connect().await;
    let db = Elephant::new();
    run(&mut connection, "CREATE TEMP TABLE notes (body text)").await;
    let attack = "'); DROP TABLE notes; --";

    connection
        .execute(
            &db.raw("INSERT INTO notes VALUES ($1)")
                .bind(attack)
                .to_sql(),
        )
        .await
        .unwrap();

    let notes = Table::new("notes");
    let body = notes.column::<String>("body");
    let rows = connection
        .query(
            &db.select(&body)
                .from(notes.clone())
                .where_(body.eq(attack))
                .to_sql()
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].get::<String, _>(0).unwrap(), attack);
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn subquery_parameters_are_numbered_globally() {
    let mut connection = connect().await;
    run(
        &mut connection,
        "CREATE TEMP TABLE authors (id int, name text, active bool)",
    )
    .await;
    run(
        &mut connection,
        "CREATE TEMP TABLE books (author_id int, title text)",
    )
    .await;
    run(
        &mut connection,
        "INSERT INTO authors VALUES (1, 'Ana', true), (2, 'Bruno', true), (3, 'Carla', false)",
    )
    .await;
    run(
        &mut connection,
        "INSERT INTO books VALUES (1, 'Rust em produção'), (2, 'Python'), (3, 'Rust avançado')",
    )
    .await;

    let db = Elephant::new();
    let authors = Table::new("authors");
    let books = Table::new("books");
    let author_id = authors.column::<i32>("id");
    let author_name = authors.column::<String>("name");
    let active = authors.column::<bool>("active");
    let book_author = books.column::<i32>("author_id");
    let title = books.column::<String>("title");

    let rust_authors = db
        .select(&book_author)
        .from(books.clone())
        .where_(title.ilike("%rust%"));
    let query = db
        .select(&author_name)
        .from(authors.clone())
        .where_(active.eq(true).and(author_id.in_subquery(rust_authors)))
        .to_sql()
        .unwrap();

    let rows = connection.query(&query).await.unwrap();
    let names: Vec<String> = rows.iter().map(|row| row.get(0).unwrap()).collect();
    assert_eq!(names, vec!["Ana".to_owned()]);
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn select_all_rows_expose_column_names() {
    let mut connection = connect().await;
    run(
        &mut connection,
        "CREATE TEMP TABLE pets (id int, name text)",
    )
    .await;
    run(&mut connection, "INSERT INTO pets VALUES (1, 'Rex')").await;

    let rows: Vec<Row> = connection
        .query(
            &Elephant::new()
                .select_all()
                .from(Table::new("pets"))
                .to_sql()
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(rows[0].column_names().collect::<Vec<_>>(), ["id", "name"]);
    assert_eq!(rows[0].get::<String, _>("name").unwrap(), "Rex");
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn empty_query_returns_no_rows() {
    let mut connection = connect().await;
    let rows = connection
        .query(&Elephant::new().raw("").to_sql())
        .await
        .unwrap();
    assert!(rows.is_empty());
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn null_parameters_are_sent_as_sql_null() {
    let mut connection = connect().await;
    let rows = connection
        .query(
            &Elephant::new()
                .raw("SELECT $1::text IS NULL")
                .bind(Value::Null)
                .to_sql(),
        )
        .await
        .unwrap();

    assert!(rows[0].get::<bool, _>(0).unwrap());
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn text_queries_show_any_type_and_stop_at_the_row_limit() {
    use std::num::NonZeroU32;

    let mut connection = connect().await;
    let limit = NonZeroU32::new(3).unwrap();
    let result = connection
        .query_text(
            "SELECT n, n::text || 'é' AS label, NULL::int AS nothing, point(n, 1) AS shape \
             FROM generate_series(1, 10) AS n",
            limit,
        )
        .await
        .unwrap();
    assert_eq!(result.columns(), ["n", "label", "nothing", "shape"]);
    assert_eq!(result.rows().len(), 3);
    assert_eq!(
        result.rows()[2],
        [
            Some("3".to_owned()),
            Some("3é".to_owned()),
            None,
            Some("(3,1)".to_owned())
        ]
    );
    assert!(result.is_truncated());

    let complete = connection
        .query_text("SELECT 1 AS one", limit)
        .await
        .unwrap();
    assert!(!complete.is_truncated());
    assert_eq!(complete.command_tag(), "SELECT 1");

    let command = connection
        .query_text("CREATE TEMPORARY TABLE m10_text (id int)", limit)
        .await
        .unwrap();
    assert_eq!(command.columns(), [] as [String; 0]);
    assert_eq!(command.command_tag(), "CREATE TABLE");

    // The suspended portal is closed and the session keeps working.
    let rows = connection
        .query(&elephant::Elephant::new().raw("SELECT 42").to_sql())
        .await
        .unwrap();
    assert_eq!(rows[0].get::<i32, _>(0).unwrap(), 42);
}
