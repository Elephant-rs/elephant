//! Session features against PostgreSQL: COPY, LISTEN/NOTIFY and advisory
//! locks. Ignored by default; see `scripts/test-postgres.sh`.

use std::time::Duration;

use elephant::{
    Column, Connection, ConnectionError, Database, Elephant, Error, PoolOptions, Table,
};

fn database_url() -> String {
    std::env::var("ELEPHANT_TEST_DATABASE_URL")
        .expect("set ELEPHANT_TEST_DATABASE_URL to run PostgreSQL tests")
}

async fn connect() -> Connection {
    Connection::connect(&database_url())
        .await
        .expect("connect to the test database")
}

async fn run(connection: &mut Connection, sql: &str) {
    connection
        .execute(&Elephant::new().raw(sql).to_sql())
        .await
        .expect(sql);
}

async fn count(connection: &mut Connection, table: &str) -> i64 {
    let rows = connection
        .query(
            &Elephant::new()
                .raw(format!("SELECT count(*) FROM {table}"))
                .to_sql(),
        )
        .await
        .unwrap();
    rows[0].get(0).unwrap()
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn notifications_travel_between_connections() {
    let mut listener = connect().await;
    let mut sender = connect().await;
    let channel = "m08 jobs \"quoted\"";
    listener.listen(channel).await.unwrap();

    sender.notify(channel, "it's ready").await.unwrap();
    let notification = tokio::time::timeout(Duration::from_secs(5), listener.next_notification())
        .await
        .expect("a notification arrives")
        .unwrap();
    assert_eq!(notification.channel(), channel);
    assert_eq!(notification.payload(), "it's ready");
    assert_ne!(notification.process_id(), 0);

    // Inside a transaction, the notification is only delivered on commit.
    let mut transaction = sender.transaction().await.unwrap();
    Elephant::new()
        .raw("SELECT pg_notify($1, $2)")
        .bind(channel)
        .bind("tx")
        .execute(&mut transaction)
        .await
        .unwrap();
    assert!(
        tokio::time::timeout(Duration::from_millis(200), listener.next_notification())
            .await
            .is_err(),
        "not delivered before commit"
    );
    transaction.commit().await.unwrap();
    let notification = tokio::time::timeout(Duration::from_secs(5), listener.next_notification())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(notification.payload(), "tx");

    // Notifications that arrive while the listener runs statements are kept.
    sender.notify(channel, "1").await.unwrap();
    sender.notify(channel, "2").await.unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    run(&mut listener, "SELECT 1").await;
    let first = listener.next_notification().await.unwrap();
    let second = listener.next_notification().await.unwrap();
    assert_eq!((first.payload(), second.payload()), ("1", "2"));

    listener.unlisten(channel).await.unwrap();
    sender.notify(channel, "ignored").await.unwrap();
    assert!(
        tokio::time::timeout(Duration::from_millis(200), listener.next_notification())
            .await
            .is_err()
    );
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn copy_streams_a_large_volume_in_and_out() {
    let mut connection = connect().await;
    run(
        &mut connection,
        "CREATE TEMPORARY TABLE m08_copy (id integer, label text, note text)",
    )
    .await;
    let table = Table::new("m08_copy");
    let id: Column<i32> = table.column("id");
    let label: Column<String> = table.column("label");
    let db = Elephant::new();

    // About 9 MB, sent a few rows at a time.
    const ROWS: i32 = 200_000;
    let copy = db
        .copy_from_stdin(table.clone())
        .columns((&id, &label))
        .to_sql()
        .unwrap();
    let mut copy_in = connection.copy_in(&copy).await.unwrap();
    let mut batch = String::new();
    for row in 0..ROWS {
        batch.push_str(&format!(
            "{row}\tlabel with tab\\t and newline\\n number {row}\n"
        ));
        if batch.len() > 10_000 {
            copy_in.send(batch.as_bytes()).await.unwrap();
            batch.clear();
        }
    }
    copy_in.send(batch.as_bytes()).await.unwrap();
    assert_eq!(copy_in.finish().await.unwrap(), ROWS as u64);
    assert_eq!(count(&mut connection, "m08_copy").await, i64::from(ROWS));

    let stored: String = db
        .select(&label)
        .from(table.clone())
        .where_(id.eq(7))
        .one(&mut connection)
        .await
        .unwrap();
    assert_eq!(stored, "label with tab\t and newline\n number 7");

    let mut copy_out = connection
        .copy_out(
            &db.copy_to_stdout(table.clone())
                .csv()
                .header()
                .to_sql()
                .unwrap(),
        )
        .await
        .unwrap();
    let mut lines = 0;
    let mut bytes = 0;
    let mut header = None;
    while let Some(chunk) = copy_out.next_chunk().await.unwrap() {
        if header.is_none() {
            header = Some(String::from_utf8(chunk.clone()).unwrap());
        }
        bytes += chunk.len();
        lines += chunk.iter().filter(|byte| **byte == b'\n').count();
    }
    assert_eq!(copy_out.rows(), Some(ROWS as u64));
    assert_eq!(header.as_deref(), Some("id,label,note\n"));
    assert!(
        lines > ROWS as usize && bytes > 8_000_000,
        "{lines} lines, {bytes} bytes"
    );

    // The connection is ready for ordinary statements afterwards.
    assert_eq!(count(&mut connection, "m08_copy").await, i64::from(ROWS));
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn copy_reads_from_and_writes_to_async_io() {
    let mut connection = connect().await;
    run(
        &mut connection,
        "CREATE TEMPORARY TABLE m08_csv (id integer, name text)",
    )
    .await;
    let table = Table::new("m08_csv");
    let db = Elephant::new();
    let csv = b"id,name\n1,\"Ana, Maria\"\n2,Bo\n";
    let mut copy_in = connection
        .copy_in(
            &db.copy_from_stdin(table.clone())
                .csv()
                .header()
                .to_sql()
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(copy_in.send_from(&csv[..]).await.unwrap(), csv.len() as u64);
    assert_eq!(copy_in.finish().await.unwrap(), 2);

    let mut output = Vec::new();
    let copy_out = connection
        .copy_out(&db.copy_to_stdout(table).csv().to_sql().unwrap())
        .await
        .unwrap();
    assert_eq!(copy_out.write_to(&mut output).await.unwrap(), 2);
    assert_eq!(output, b"1,\"Ana, Maria\"\n2,Bo\n");
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn failed_aborted_and_abandoned_copies_keep_nothing() {
    let mut connection = connect().await;
    run(
        &mut connection,
        "CREATE TEMPORARY TABLE m08_strict (id integer)",
    )
    .await;
    let copy = Elephant::new()
        .copy_from_stdin(Table::new("m08_strict"))
        .to_sql()
        .unwrap();

    let mut invalid = connection.copy_in(&copy).await.unwrap();
    invalid.send(b"1\nnot a number\n3\n").await.unwrap();
    let error = invalid.finish().await.unwrap_err();
    assert!(
        matches!(&error, Error::Database(error) if error.code() == "22P02"),
        "{error}"
    );

    let mut aborted = connection.copy_in(&copy).await.unwrap();
    aborted.send(b"1\n").await.unwrap();
    aborted.abort("changed my mind").await.unwrap();

    {
        let mut abandoned = connection.copy_in(&copy).await.unwrap();
        abandoned.send(b"1\n2\n").await.unwrap();
    }
    assert_eq!(count(&mut connection, "m08_strict").await, 0);

    // A copy out dropped half-way is drained on the next use.
    run(
        &mut connection,
        "INSERT INTO m08_strict SELECT generate_series(1, 5000)",
    )
    .await;
    {
        let mut partial = connection
            .copy_out(
                &Elephant::new()
                    .copy_to_stdout(Table::new("m08_strict"))
                    .to_sql()
                    .unwrap(),
            )
            .await
            .unwrap();
        assert!(partial.next_chunk().await.unwrap().is_some());
    }
    assert_eq!(count(&mut connection, "m08_strict").await, 5000);

    let not_copy = Elephant::new().raw("SELECT 1").to_sql();
    assert!(matches!(
        connection.copy_in(&not_copy).await,
        Err(Error::Connection(ConnectionError::NotCopy))
    ));
    assert!(matches!(
        connection.copy_out(&copy).await,
        Err(Error::Connection(ConnectionError::NotCopy))
    ));
    let with_parameter = Elephant::new()
        .raw("COPY m08_strict FROM STDIN")
        .bind(1)
        .to_sql();
    assert!(matches!(
        connection.copy_in(&with_parameter).await,
        Err(Error::Connection(ConnectionError::CopyWithParameters))
    ));

    // COPY FROM STDIN through `execute` fails instead of hanging.
    let error = connection.execute(&copy).await.unwrap_err();
    assert!(
        matches!(&error, Error::Database(error) if error.code() == "57014"),
        "{error}"
    );
    assert_eq!(count(&mut connection, "m08_strict").await, 5000);
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn advisory_locks_are_session_or_transaction_scoped() {
    let mut first = connect().await;
    let mut second = connect().await;
    let key = 0x0008_0001;

    first.advisory_lock(key).await.unwrap();
    first.advisory_lock(key).await.unwrap();
    assert!(!second.try_advisory_lock(key).await.unwrap());
    assert!(first.advisory_unlock(key).await.unwrap());
    assert!(
        !second.try_advisory_lock(key).await.unwrap(),
        "still held once"
    );
    assert!(first.advisory_unlock(key).await.unwrap());
    assert!(
        !first.advisory_unlock(key).await.unwrap(),
        "not held any more"
    );
    assert!(second.try_advisory_lock(key).await.unwrap());
    assert!(second.advisory_unlock(key).await.unwrap());

    let mut transaction = first.transaction().await.unwrap();
    transaction.advisory_xact_lock(key).await.unwrap();
    assert!(!second.try_advisory_lock(key).await.unwrap());
    transaction.commit().await.unwrap();
    assert!(second.try_advisory_lock(key).await.unwrap());
    second.advisory_unlock(key).await.unwrap();

    let mut transaction = first.transaction().await.unwrap();
    assert!(transaction.try_advisory_xact_lock(key).await.unwrap());
    drop(transaction);
    run(&mut first, "SELECT 1").await;
    assert!(
        second.try_advisory_lock(key).await.unwrap(),
        "released by the rollback"
    );
}

/// Polls until the condition holds, for effects of the pool's background
/// clean-up.
async fn eventually(mut condition: impl AsyncFnMut() -> bool) -> bool {
    for _ in 0..100 {
        if condition().await {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    false
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn pooled_sessions_never_return_holding_locks_or_listening() {
    let database = Database::connect(PoolOptions::new().max_connections(2), &database_url())
        .await
        .unwrap();
    let mut other = connect().await;
    let key = 0x0008_0002;

    let mut pooled = database.acquire().await.unwrap();
    pooled.advisory_lock(key).await.unwrap();
    pooled.listen("m08_pool_channel").await.unwrap();
    drop(pooled);

    // Released as soon as the connection is back, not on its next use.
    assert!(
        eventually(async || {
            let taken = other.try_advisory_lock(key).await.unwrap();
            if taken {
                other.advisory_unlock(key).await.unwrap();
            }
            taken
        })
        .await,
        "the pool released the session advisory lock"
    );
    let listening = Elephant::new()
        .raw("SELECT count(*) FROM pg_listening_channels()")
        .to_sql();
    let mut reused = database.acquire().await.unwrap();
    let rows = reused.query(&listening).await.unwrap();
    assert_eq!(rows[0].get::<i64, _>(0).unwrap(), 0);
    drop(reused);

    // A dropped transaction's row locks are released while the connection
    // is idle.
    run(
        &mut other,
        "CREATE TABLE IF NOT EXISTS m08_pool_rows (id integer)",
    )
    .await;
    run(&mut other, "TRUNCATE m08_pool_rows").await;
    run(&mut other, "INSERT INTO m08_pool_rows VALUES (1)").await;
    let mut transaction = database.transaction().await.unwrap();
    Elephant::new()
        .raw("UPDATE m08_pool_rows SET id = 2")
        .execute(&mut transaction)
        .await
        .unwrap();
    drop(transaction);
    run(&mut other, "SET lock_timeout = '2s'").await;
    run(&mut other, "UPDATE m08_pool_rows SET id = 3").await;
    run(&mut other, "DROP TABLE m08_pool_rows").await;
}
