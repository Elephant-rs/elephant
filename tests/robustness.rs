//! Robustness tests: prepared statement cache, binary values, cancellation,
//! recovery of abandoned operations, timeouts, notices and session settings.
//!
//! The PostgreSQL tests are ignored by default; run them with
//! `scripts/test-postgres.sh start`, then
//! `ELEPHANT_TEST_DATABASE_URL=... cargo test -- --ignored`.

use std::time::{Duration, Instant};

use elephant::{
    ConnectOptions, Connection, ConnectionError, Database, Elephant, Error, PoolOptions, Value,
};
use tokio::net::TcpListener;

fn options() -> ConnectOptions {
    std::env::var("ELEPHANT_TEST_DATABASE_URL")
        .expect("set ELEPHANT_TEST_DATABASE_URL to run PostgreSQL tests")
        .parse()
        .expect("valid test database URL")
}

async fn connect_with(options: ConnectOptions) -> Connection {
    Connection::connect_with(&options)
        .await
        .expect("connect to the test database")
}

async fn run(connection: &mut Connection, sql: &str) {
    connection
        .execute(&Elephant::new().raw(sql).to_sql())
        .await
        .expect(sql);
}

async fn scalar<T: elephant::Decode>(connection: &mut Connection, sql: &str) -> T {
    let rows = connection
        .query(&Elephant::new().raw(sql).to_sql())
        .await
        .expect(sql);
    rows[0].get(0).expect(sql)
}

/// The names of this session's prepared statements, by their SQL.
async fn prepared_statements(connection: &mut Connection) -> Vec<String> {
    connection
        .query(
            &Elephant::new()
                .raw(
                    "SELECT statement FROM pg_prepared_statements \
                     WHERE name LIKE 'elephant_%' ORDER BY statement",
                )
                .to_sql(),
        )
        .await
        .unwrap()
        .iter()
        .map(|row| row.get(0).unwrap())
        .collect()
}

/// Starts a query that never finishes on its own and abandons it once it is
/// running on the server.
async fn abandon_long_query(connection: &mut Connection) {
    let sleep = Elephant::new().raw("SELECT pg_sleep(60)").to_sql();
    tokio::select! {
        _ = connection.query(&sleep) => panic!("pg_sleep(60) finished"),
        () = tokio::time::sleep(Duration::from_millis(200)) => {}
    }
}

#[tokio::test]
async fn connect_timeout_bounds_a_server_that_never_answers() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = tokio::spawn(async move {
        let (socket, _) = listener.accept().await.unwrap();
        tokio::time::sleep(Duration::from_secs(5)).await;
        drop(socket);
    });

    let options = ConnectOptions::new()
        .host("127.0.0.1")
        .port(port)
        .user("app")
        .ssl_mode(elephant::SslMode::Disable)
        .connect_timeout(Duration::from_millis(200));
    let started = Instant::now();
    let result = Connection::connect_with(&options).await;

    assert!(matches!(
        result,
        Err(Error::Connection(ConnectionError::ConnectTimeout))
    ));
    assert!(started.elapsed() < Duration::from_secs(2));
    server.abort();
}

#[cfg(not(feature = "tls"))]
#[tokio::test]
async fn modes_that_require_tls_fail_without_the_tls_feature() {
    for mode in ["require", "verify-ca", "verify-full"] {
        let result =
            Connection::connect(&format!("postgres://app@127.0.0.1:1/db?sslmode={mode}")).await;
        assert!(matches!(
            result,
            Err(Error::Connection(ConnectionError::TlsNotSupported { sslmode })) if sslmode == mode
        ));
    }
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn repeated_statements_reuse_one_prepared_statement() {
    let mut connection = connect_with(options()).await;
    let query = Elephant::new().raw("SELECT $1 + 1").bind(41_i32).to_sql();
    for _ in 0..3 {
        let rows = connection.query(&query).await.unwrap();
        assert_eq!(rows[0].get::<i32, _>(0).unwrap(), 42);
    }

    let executions: i64 = scalar(
        &mut connection,
        "SELECT generic_plans + custom_plans FROM pg_prepared_statements \
         WHERE statement = 'SELECT $1 + 1'",
    )
    .await;
    assert_eq!(executions, 3);
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn the_statement_cache_evicts_and_closes_the_least_recently_used() {
    let mut connection = connect_with(options().statement_cache_capacity(2)).await;
    for sql in ["SELECT 'a'", "SELECT 'b'", "SELECT 'c'"] {
        run(&mut connection, sql).await;
    }

    // Listing the statements is itself cached, evicting 'b'.
    let statements = prepared_statements(&mut connection).await;
    assert_eq!(statements.len(), 2);
    assert!(statements.contains(&"SELECT 'c'".to_owned()));
    assert!(!statements.contains(&"SELECT 'a'".to_owned()));
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn a_disabled_cache_prepares_nothing() {
    let mut connection = connect_with(options().statement_cache_capacity(0)).await;
    run(&mut connection, "SELECT 1").await;
    run(&mut connection, "SELECT 1").await;
    assert!(prepared_statements(&mut connection).await.is_empty());
}

// A schema change that alters a cached statement's result columns makes
// PostgreSQL refuse it with 0A000. Outside a transaction the statement is
// prepared and run again; inside one the error has aborted the transaction,
// so it is returned, and the statement is prepared again next time.
#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn a_result_type_change_invalidates_the_cached_statement() {
    let mut connection = connect_with(options()).await;
    run(
        &mut connection,
        "CREATE TEMPORARY TABLE m07_cache (value integer)",
    )
    .await;
    run(&mut connection, "INSERT INTO m07_cache VALUES (1)").await;
    let select = Elephant::new().raw("SELECT * FROM m07_cache").to_sql();
    connection.query(&select).await.unwrap();

    run(
        &mut connection,
        "ALTER TABLE m07_cache ALTER value TYPE bigint",
    )
    .await;
    let rows = connection.query(&select).await.unwrap();
    assert_eq!(rows[0].get::<i64, _>(0).unwrap(), 1);

    run(&mut connection, "ALTER TABLE m07_cache ADD label text").await;
    let mut streamed = Elephant::new()
        .raw("SELECT * FROM m07_cache")
        .stream(&mut connection)
        .await
        .unwrap();
    let row = streamed.next().await.unwrap().expect("a row");
    assert_eq!(row.get::<Option<String>, _>(1).unwrap(), None);
    assert!(streamed.next().await.unwrap().is_none());
    drop(streamed);

    run(&mut connection, "ALTER TABLE m07_cache DROP label").await;
    let mut transaction = connection.transaction().await.unwrap();
    let error = Elephant::new()
        .raw("SELECT * FROM m07_cache")
        .all(&mut transaction)
        .await
        .unwrap_err();
    let database = error.as_database_error().expect("a server error");
    assert_eq!(database.code(), "0A000");
    assert_eq!(
        database.message(),
        "cached plan must not change result type"
    );
    transaction.rollback().await.unwrap();
    let rows = connection.query(&select).await.unwrap();
    assert_eq!(rows[0].get::<i64, _>(0).unwrap(), 1);
}

// DEALLOCATE ALL, run by some poolers and tools, removes every prepared
// statement; the cache notices on the next use and prepares it again.
#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn deallocated_statements_are_prepared_again() {
    let mut connection = connect_with(options()).await;
    let select = Elephant::new().raw("SELECT 41 + 1").to_sql();
    connection.query(&select).await.unwrap();
    connection
        .execute(&Elephant::new().raw("DEALLOCATE ALL").to_sql())
        .await
        .unwrap();
    let rows = connection.query(&select).await.unwrap();
    assert_eq!(rows[0].get::<i32, _>(0).unwrap(), 42);
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn every_supported_type_round_trips_in_binary() {
    let mut connection = connect_with(options()).await;
    let bytes: Vec<u8> = (0..=255).collect();
    let query = Elephant::new()
        .raw("SELECT $1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11::integer")
        .bind(true)
        .bind(i16::MIN)
        .bind(i32::MAX)
        .bind(i64::MIN)
        .bind(-1.5_f32)
        .bind(0.1_f64)
        .bind(f64::NEG_INFINITY)
        .bind(f64::NAN)
        .bind("olá, \u{1F418}")
        .bind(bytes.clone())
        .bind(None::<i32>)
        .to_sql();
    let row = connection.query(&query).await.unwrap().remove(0);

    assert!(row.get::<bool, _>(0).unwrap());
    assert_eq!(row.get::<i16, _>(1).unwrap(), i16::MIN);
    assert_eq!(row.get::<i32, _>(2).unwrap(), i32::MAX);
    assert_eq!(row.get::<i64, _>(3).unwrap(), i64::MIN);
    assert_eq!(row.get::<f32, _>(4).unwrap(), -1.5);
    assert_eq!(row.get::<f64, _>(5).unwrap(), 0.1);
    assert_eq!(row.get::<f64, _>(6).unwrap(), f64::NEG_INFINITY);
    assert!(row.get::<f64, _>(7).unwrap().is_nan());
    assert_eq!(row.get::<String, _>(8).unwrap(), "olá, \u{1F418}");
    assert_eq!(row.get::<Vec<u8>, _>(9).unwrap(), bytes);
    assert_eq!(row.get::<Option<i32>, _>(10).unwrap(), None);
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn declared_parameter_types_reach_the_server() {
    let mut connection = connect_with(options()).await;
    let query = Elephant::new()
        .raw("SELECT pg_typeof($1)::text, pg_typeof($2)::text, pg_typeof($3)::text, pg_typeof($4)::text")
        .bind(1_i16)
        .bind(1_i64)
        .bind(1.0_f32)
        .bind(Value::Bytes(vec![1]))
        .to_sql();
    let row = connection.query(&query).await.unwrap().remove(0);
    let types: Vec<String> = (0..4).map(|index| row.get(index).unwrap()).collect();
    assert_eq!(types, ["smallint", "bigint", "real", "bytea"]);
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn a_cancel_token_cancels_a_running_statement() {
    let mut connection = connect_with(options()).await;
    let token = connection.cancel_token().expect("a cancellation key");
    let canceller = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(200)).await;
        token.cancel().await.unwrap();
    });

    let started = Instant::now();
    let error = connection
        .query(&Elephant::new().raw("SELECT pg_sleep(60)").to_sql())
        .await
        .unwrap_err();
    canceller.await.unwrap();

    assert_eq!(
        error.as_database_error().map(|error| error.code()),
        Some("57014")
    );
    assert!(started.elapsed() < Duration::from_secs(10));
    assert_eq!(scalar::<i32>(&mut connection, "SELECT 1").await, 1);
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn an_abandoned_quick_statement_is_drained() {
    let mut connection = connect_with(options()).await;
    let quick = Elephant::new().raw("SELECT pg_sleep(0.05), 7").to_sql();
    tokio::select! {
        biased;
        _ = connection.query(&quick) => panic!("the statement finished at once"),
        () = std::future::ready(()) => {}
    }

    assert_eq!(scalar::<i32>(&mut connection, "SELECT 1").await, 1);
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn an_abandoned_long_statement_is_cancelled_and_the_connection_reused() {
    let mut connection = connect_with(options()).await;
    abandon_long_query(&mut connection).await;

    let started = Instant::now();
    assert_eq!(scalar::<i32>(&mut connection, "SELECT 1").await, 1);
    assert!(started.elapsed() < Duration::from_secs(10));
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn an_abandoned_statement_never_leaks_into_the_next_response() {
    let mut connection = connect_with(options()).await;
    for value in 0..20_i32 {
        let abandoned = Elephant::new().raw("SELECT $1 + 1000").bind(value).to_sql();
        tokio::select! {
            biased;
            _ = connection.query(&abandoned) => {}
            () = std::future::ready(()) => {}
        }
        let query = Elephant::new().raw("SELECT $1").bind(value).to_sql();
        let rows = connection.query(&query).await.unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].get::<i32, _>(0).unwrap(), value);
    }
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn a_pooled_connection_with_an_abandoned_statement_is_recovered() {
    let database = Database::connect_with(PoolOptions::new().max_connections(1), options())
        .await
        .unwrap();
    {
        let mut connection = database.acquire().await.unwrap();
        abandon_long_query(&mut connection).await;
    }

    let started = Instant::now();
    let mut connection = database.acquire().await.unwrap();
    assert_eq!(scalar::<i32>(&mut connection, "SELECT 1").await, 1);
    assert!(started.elapsed() < Duration::from_secs(10));
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn the_statement_timeout_cancels_on_the_server_and_keeps_the_connection() {
    let mut connection =
        connect_with(options().statement_timeout(Duration::from_millis(200))).await;
    let started = Instant::now();
    let result = connection
        .query(&Elephant::new().raw("SELECT pg_sleep(60)").to_sql())
        .await;

    assert!(matches!(
        result,
        Err(Error::Connection(ConnectionError::StatementTimeout))
    ));
    assert!(started.elapsed() < Duration::from_secs(10));
    assert_eq!(scalar::<i32>(&mut connection, "SELECT 1").await, 1);
    assert_eq!(
        scalar::<String>(&mut connection, "SHOW transaction_isolation").await,
        "read committed"
    );
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn session_parameters_are_applied_at_startup() {
    let mut connection = connect_with(
        options()
            .session_parameter("search_path", "m07_absent, public")
            .session_parameter("statement_timeout", "1500ms"),
    )
    .await;
    assert_eq!(
        scalar::<String>(&mut connection, "SHOW search_path").await,
        "m07_absent, public"
    );
    assert_eq!(
        scalar::<String>(&mut connection, "SHOW statement_timeout").await,
        "1500ms"
    );

    let url = std::env::var("ELEPHANT_TEST_DATABASE_URL").unwrap();
    let separator = if url.contains('?') { '&' } else { '?' };
    let mut from_url: Connection = Connection::connect(&format!(
        "{url}{separator}options=-c%20statement_timeout%3D2s"
    ))
    .await
    .unwrap();
    assert_eq!(
        scalar::<String>(&mut from_url, "SHOW statement_timeout").await,
        "2s"
    );
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn server_parameters_follow_parameter_status_messages() {
    let mut connection = connect_with(options()).await;
    run(&mut connection, "SET TIME ZONE 'America/Sao_Paulo'").await;
    assert_eq!(
        connection.server_parameter("TimeZone"),
        Some("America/Sao_Paulo")
    );
    run(&mut connection, "SET application_name = 'm07'").await;
    assert_eq!(connection.server_parameter("application_name"), Some("m07"));
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn notices_do_not_interrupt_execution() {
    let mut connection = connect_with(options()).await;
    let rows = connection
        .query(
            &Elephant::new()
                .raw(
                    "SELECT 1 AS value FROM (SELECT set_config('client_min_messages', 'notice', true)) AS s",
                )
                .to_sql(),
        )
        .await
        .unwrap();
    assert_eq!(rows.len(), 1);
    run(
        &mut connection,
        "DO $$ BEGIN RAISE NOTICE 'a notice'; RAISE WARNING 'a warning'; END $$",
    )
    .await;
    // ROLLBACK outside a transaction is a warning, not an error.
    run(&mut connection, "ROLLBACK").await;
    assert_eq!(scalar::<i32>(&mut connection, "SELECT 2").await, 2);
}
