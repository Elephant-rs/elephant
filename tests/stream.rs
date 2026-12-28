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
        .raw("SELECT generate_series(1, 50000000)")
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
        .raw("SELECT generate_series(1, 50000000)")
        .stream_as::<i32>(&database)
        .await?;
    assert_eq!(rows.next().await?, Some(1));
    drop(rows);

    let row = Elephant::new().raw("SELECT 'pool' ").one(&database).await?;
    assert_eq!(row.get::<String, _>(0).ok().as_deref(), Some("pool"));
    Ok(())
}

/// Reads `count` rows of a stream of integers, checking they count from 1.
async fn read_rows(rows: &mut elephant::RowStream<'_, i32>, count: i32) -> Result<(), Error> {
    for expected in 1..=count {
        assert_eq!(rows.next().await?, Some(expected));
    }
    Ok(())
}

async fn still_usable(transaction: &mut elephant::Transaction<'_>) -> Result<(), Error> {
    let row = Elephant::new()
        .raw("SELECT 1")
        .one(&mut *transaction)
        .await?;
    assert_eq!(row.get::<i32, _>(0).ok(), Some(1));
    Ok(())
}

// Inside a transaction a stream asks for its rows in batches, so dropping
// it never cancels the statement, which would abort the transaction:
// mid-batch the rest of the batch is drained, and between batches there is
// nothing to finish.
#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn an_abandoned_stream_keeps_its_transaction() -> Result<(), Error> {
    let mut connection = connect().await;
    let huge = "SELECT generate_series(1, 50000000)";
    for stop_after in [1, 999, 1000, 1001, 2500] {
        let mut transaction = connection.transaction().await?;
        Elephant::new()
            .raw("CREATE TEMPORARY TABLE stream_kept (id int) ON COMMIT DROP")
            .execute(&mut transaction)
            .await?;
        let mut rows = Elephant::new()
            .raw(huge)
            .stream_as::<i32>(&mut transaction)
            .await?;
        read_rows(&mut rows, stop_after).await?;
        drop(rows);
        still_usable(&mut transaction).await?;
        Elephant::new()
            .raw("INSERT INTO stream_kept VALUES ($1)")
            .bind(stop_after)
            .execute(&mut transaction)
            .await?;
        transaction.commit().await?;
    }
    Ok(())
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn a_stream_in_a_transaction_reads_every_batch() -> Result<(), Error> {
    let mut connection = connect().await;
    let mut transaction = connection.transaction().await?;
    for total in [0, 1, 1000, 1001, 3000] {
        let mut rows = Elephant::new()
            .raw("SELECT g FROM generate_series(1, $1) AS g")
            .bind(total)
            .stream_as::<i32>(&mut transaction)
            .await?;
        read_rows(&mut rows, total).await?;
        assert_eq!(rows.next().await?, None);
        assert_eq!(rows.next().await?, None);
    }

    // An error in a later batch follows the rows before it, and then
    // aborts the transaction as any failed statement does.
    let mut rows = Elephant::new()
        .raw("SELECT 2500 / (2500 - g) FROM generate_series(1, 3000) AS g")
        .stream_as::<i32>(&mut transaction)
        .await?;
    let mut read = 0;
    let error = loop {
        match rows.next().await {
            Ok(Some(_)) => read += 1,
            Ok(None) => panic!("the division by zero was not reported"),
            Err(error) => break error,
        }
    };
    drop(rows);
    assert_eq!(read, 2499);
    assert!(
        matches!(&error, Error::Database(error) if error.code() == "22012"),
        "{error:?}"
    );
    assert!(matches!(
        transaction.commit().await,
        Err(Error::Transaction(TransactionError::RolledBack))
    ));
    Ok(())
}

// Outside a transaction, a statement still running after the recovery
// grace is cancelled; that aborts nothing, and the savepoint shown in the
// guide also keeps the transaction around a stream.
#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn an_abandoned_stream_in_a_savepoint() -> Result<(), Error> {
    let mut connection = connect().await;
    let mut transaction = connection.transaction().await?;
    let mut savepoint = transaction.savepoint().await?;
    let mut rows = Elephant::new()
        .raw("SELECT generate_series(1, 50000000)")
        .stream_as::<i32>(&mut savepoint)
        .await?;
    assert_eq!(rows.next().await?, Some(1));
    drop(rows);
    savepoint.rollback().await?;
    still_usable(&mut transaction).await?;
    transaction.commit().await?;
    Ok(())
}
