//! Streaming results: rows read and decoded one at a time, against a real
//! PostgreSQL server.

use std::time::Duration;

use elephant::{Connection, Database, Elephant, Error, PoolOptions, Row, Table, TransactionError};

fn database_url() -> String {
    std::env::var("ELEPHANT_TEST_DATABASE_URL")
        .expect("set ELEPHANT_TEST_DATABASE_URL to run PostgreSQL tests")
}

async fn single_connection_pool() -> Database {
    Database::connect(
        PoolOptions::new()
            .max_connections(1)
            .acquire_timeout(Duration::from_secs(5)),
        &database_url(),
    )
    .await
    .expect("connect the pool")
}

async fn connect() -> Connection {
    Connection::connect(&database_url())
        .await
        .expect("connect to the test database")
}

#[derive(Debug, PartialEq, Table)]
#[table(name = "stream_events")]
pub struct Event {
    #[column(primary_key)]
    pub id: i32,
    pub name: String,
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn a_large_result_is_read_row_by_row() -> Result<(), Error> {
    let database = single_connection_pool().await;
    let mut rows = Elephant::new()
        .raw("SELECT g, 'row ' || g FROM generate_series(1, $1) AS g")
        .bind(200_000_i32)
        .stream_as::<(i32, String)>(&database)
        .await?;

    let mut count = 0_i64;
    let mut sum = 0_i64;
    while let Some((number, label)) = rows.next().await? {
        count += 1;
        sum += i64::from(number);
        if number == 7 {
            assert_eq!(label, "row 7");
        }
    }
    assert_eq!(count, 200_000);
    assert_eq!(sum, 200_000 * 200_001 / 2);
    assert!(
        rows.next().await?.is_none(),
        "a finished stream stays finished"
    );
    Ok(())
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn a_typed_query_streams_its_projection() -> Result<(), Error> {
    let mut connection = connect().await;
    let sql = Elephant::new();
    sql.raw("CREATE TEMPORARY TABLE stream_events (id integer PRIMARY KEY, name text NOT NULL)")
        .execute(&mut connection)
        .await?;
    sql.raw("INSERT INTO stream_events SELECT g, 'event ' || g FROM generate_series(1, 5) AS g")
        .execute(&mut connection)
        .await?;

    let mut transaction = connection.transaction().await?;
    let mut events = sql
        .select_all()
        .from(Event::table())
        .where_(Event::id.gt(3))
        .order_by(Event::id.asc())
        .stream_as::<Event>(&mut transaction)
        .await?;
    let mut streamed = Vec::new();
    while let Some(event) = events.next().await? {
        streamed.push(event);
    }
    assert_eq!(
        streamed,
        vec![
            Event {
                id: 4,
                name: "event 4".to_owned()
            },
            Event {
                id: 5,
                name: "event 5".to_owned()
            },
        ]
    );

    let mut names = sql
        .select(Event::name)
        .from(Event::table())
        .order_by(Event::id.desc())
        .stream(&mut transaction)
        .await?;
    assert_eq!(names.next().await?, Some("event 5".to_owned()));
    drop(names);

    transaction.commit().await?;
    Ok(())
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn an_error_in_a_later_row_follows_the_rows_before_it() -> Result<(), Error> {
    let mut connection = connect().await;
    let mut rows = Elephant::new()
        .raw("SELECT 10 / (5 - g) FROM generate_series(1, 10) AS g")
        .stream_as::<i32>(&mut connection)
        .await?;

    let mut values = Vec::new();
    let error = loop {
        match rows.next().await {
            Ok(Some(value)) => values.push(value),
            Ok(None) => panic!("the division by zero must fail the statement"),
            Err(error) => break error,
        }
    };
    assert_eq!(values, vec![2, 3, 5, 10]);
    assert_eq!(
        error.as_database_error().map(|error| error.code()),
        Some("22012")
    );
    assert!(rows.next().await?.is_none());
    drop(rows);

    let row: Row = Elephant::new().raw("SELECT 1").one(&mut connection).await?;
    assert_eq!(row.get::<i32, _>(0).ok(), Some(1));
    Ok(())
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn an_abandoned_stream_leaves_the_connection_usable() -> Result<(), Error> {
    let mut connection = connect().await;
    let mut rows = Elephant::new()
        .raw("SELECT g FROM generate_series(1, 50000000) AS g")
        .stream_as::<i32>(&mut connection)
        .await?;
    assert_eq!(rows.next().await?, Some(1));
    drop(rows);

    let row = Elephant::new()
        .raw("SELECT $1::text")
        .bind("after")
        .one(&mut connection)
        .await?;
    assert_eq!(row.get::<String, _>(0).ok().as_deref(), Some("after"));
    Ok(())
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn a_pooled_stream_returns_its_connection_when_dropped() -> Result<(), Error> {
    let database = single_connection_pool().await;
    let mut rows = Elephant::new()
        .raw("SELECT g FROM generate_series(1, 50000000) AS g")
        .stream_as::<i32>(&database)
        .await?;
    assert_eq!(rows.next().await?, Some(1));
    drop(rows);

    let row = Elephant::new().raw("SELECT 'pool' ").one(&database).await?;
    assert_eq!(row.get::<String, _>(0).ok().as_deref(), Some("pool"));
    Ok(())
}

// A statement still running after the recovery grace is cancelled, and a
// cancelled statement aborts the transaction it runs in, as any failed
// statement does in PostgreSQL. A result that finishes within the grace
// leaves the transaction intact, and so does rolling back a savepoint
// around a stream that had to be cancelled.
#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn an_abandoned_stream_in_a_transaction() -> Result<(), Error> {
    let mut connection = connect().await;

    let mut transaction = connection.transaction().await?;
    let mut rows = Elephant::new()
        .raw("SELECT g FROM generate_series(1, 100) AS g")
        .stream_as::<i32>(&mut transaction)
        .await?;
    assert_eq!(rows.next().await?, Some(1));
    drop(rows);
    let row = Elephant::new()
        .raw("SELECT 1")
        .one(&mut transaction)
        .await?;
    assert_eq!(row.get::<i32, _>(0).ok(), Some(1));
    transaction.commit().await?;

    let mut transaction = connection.transaction().await?;
    let mut rows = Elephant::new()
        .raw("SELECT g FROM generate_series(1, 50000000) AS g")
        .stream_as::<i32>(&mut transaction)
        .await?;
    assert_eq!(rows.next().await?, Some(1));
    drop(rows);
    let error = Elephant::new().raw("SELECT 1").one(&mut transaction).await;
    assert!(
        matches!(&error, Err(Error::Database(error)) if error.code() == "25P02"),
        "{error:?}"
    );
    let committed = transaction.commit().await;
    assert!(
        matches!(
            committed,
            Err(Error::Transaction(TransactionError::RolledBack))
        ),
        "{committed:?}"
    );

    let mut transaction = connection.transaction().await?;
    let mut savepoint = transaction.savepoint().await?;
    let mut rows = Elephant::new()
        .raw("SELECT g FROM generate_series(1, 50000000) AS g")
        .stream_as::<i32>(&mut savepoint)
        .await?;
    assert_eq!(rows.next().await?, Some(1));
    drop(rows);
    savepoint.rollback().await?;
    let row = Elephant::new()
        .raw("SELECT 2")
        .one(&mut transaction)
        .await?;
    assert_eq!(row.get::<i32, _>(0).ok(), Some(2));
    transaction.commit().await?;
    Ok(())
}
