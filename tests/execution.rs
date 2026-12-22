//! Execution, pool and transaction tests against a real PostgreSQL server.
//!
//! Run with `scripts/test-postgres.sh start`, then
//! `ELEPHANT_TEST_DATABASE_URL=... cargo test -- --ignored`.
//! Each test uses its own tables, so tests can run concurrently.

use std::time::Duration;

use elephant::{
    Column, Connection, Database, DecodeError, Elephant, Error, ExpectedRows, FromRow,
    IsolationLevel, PoolError, PoolOptions, Row, Table, TransactionError, TransactionOptions,
    count, sum,
};

fn database_url() -> String {
    std::env::var("ELEPHANT_TEST_DATABASE_URL")
        .expect("set ELEPHANT_TEST_DATABASE_URL to run PostgreSQL tests")
}

async fn database(max_connections: usize) -> Database {
    Database::connect(
        PoolOptions::new()
            .max_connections(max_connections)
            .acquire_timeout(Duration::from_secs(5)),
        &database_url(),
    )
    .await
    .expect("connect the pool")
}

async fn run(database: &Database, sql: &str) {
    Elephant::new()
        .raw(sql)
        .execute(database)
        .await
        .unwrap_or_else(|error| panic!("{sql}: {error}"));
}

/// Recreates a table for one test, with the given column definitions.
async fn table(database: &Database, name: &str, columns: &str) -> Table {
    run(database, &format!("DROP TABLE IF EXISTS {name} CASCADE")).await;
    run(database, &format!("CREATE TABLE {name} ({columns})")).await;
    Table::new(name)
}

struct Users {
    table: Table,
    id: Column<i32>,
    name: Column<String>,
}

struct Posts {
    table: Table,
    id: Column<i32>,
    user_id: Column<i32>,
    published: Column<bool>,
}

/// The users and posts of the Milestone 02 Definition of Done.
async fn blog(database: &Database, prefix: &str) -> (Users, Posts) {
    let users_name = format!("{prefix}_users");
    let posts_name = format!("{prefix}_posts");
    run(database, &format!("DROP TABLE IF EXISTS {posts_name}")).await;
    let users = table(
        database,
        &users_name,
        "id integer PRIMARY KEY, name text NOT NULL",
    )
    .await;
    let posts = table(
        database,
        &posts_name,
        "id integer PRIMARY KEY, user_id integer NOT NULL, published boolean NOT NULL",
    )
    .await;
    run(
        database,
        &format!("INSERT INTO {users_name} VALUES (1, 'Ana'), (2, 'Bruno'), (3, 'Carla')"),
    )
    .await;
    run(
        database,
        &format!(
            "INSERT INTO {posts_name} VALUES \
             (1, 1, true), (2, 1, true), (3, 1, true), (4, 2, true), (5, 2, false), \
             (6, 3, true), (7, 3, true), (8, 3, true), (9, 3, true), (10, 3, true)"
        ),
    )
    .await;
    (
        Users {
            id: users.column("id"),
            name: users.column("name"),
            table: users,
        },
        Posts {
            id: posts.column("id"),
            user_id: posts.column("user_id"),
            published: posts.column("published"),
            table: posts,
        },
    )
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn the_milestone_02_query_returns_typed_rows_through_the_database() {
    let database = database(4).await;
    let (users, posts) = blog(&database, "m04_dod").await;

    let rows: Vec<(i32, String, i64)> = Elephant::new()
        .select((&users.id, &users.name, count(&posts.id).alias("post_count")))
        .from(users.table.clone())
        .left_join(posts.table.clone(), posts.user_id.eq(&users.id))
        .where_(posts.published.eq(true))
        .group_by((&users.id, &users.name))
        .having(count(&posts.id).gt(2))
        .order_by(count(&posts.id).desc())
        .limit(10)
        .all(&database)
        .await
        .expect("run the query");

    assert_eq!(
        rows,
        vec![(3, "Carla".to_owned(), 5), (1, "Ana".to_owned(), 3)]
    );
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn one_and_optional_check_the_row_count() {
    let database = database(2).await;
    let (users, _) = blog(&database, "m04_count").await;
    let by_id = |id: i32| {
        Elephant::new()
            .select(&users.name)
            .from(users.table.clone())
            .where_(users.id.eq(id))
    };

    assert_eq!(by_id(2).one(&database).await.ok(), Some("Bruno".to_owned()));
    assert_eq!(
        by_id(2).optional(&database).await.ok(),
        Some(Some("Bruno".to_owned()))
    );
    assert_eq!(by_id(9).optional(&database).await.ok(), Some(None));

    let missing = by_id(9).one(&database).await;
    assert!(matches!(
        missing,
        Err(Error::RowCount(ref error))
            if error.actual() == 0 && error.expected() == ExpectedRows::ExactlyOne
    ));

    let everyone = Elephant::new()
        .select(&users.name)
        .from(users.table.clone());
    let several = everyone.one(&database).await;
    assert!(matches!(several, Err(Error::RowCount(ref error)) if error.actual() == 3));
    let several = everyone.optional(&database).await;
    assert!(matches!(
        several,
        Err(Error::RowCount(ref error))
            if error.actual() == 3 && error.expected() == ExpectedRows::AtMostOne
    ));
    assert_eq!(
        format!("{}", several.expect_err("an error")),
        "expected at most one row, but the query returned 3"
    );
}

#[derive(Debug, PartialEq)]
struct User {
    id: i32,
    name: String,
}

impl FromRow for User {
    fn from_row(row: Row) -> Result<Self, DecodeError> {
        Ok(Self {
            id: row.get("id")?,
            name: row.get("name")?,
        })
    }
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn select_star_produces_rows_and_structs_map_them() {
    let database = database(2).await;
    let (users, _) = blog(&database, "m04_star").await;
    let query = Elephant::new()
        .select_all()
        .from(users.table.clone())
        .order_by(users.id.asc());

    let rows: Vec<Row> = query.all(&database).await.expect("select *");
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0].column_names().collect::<Vec<_>>(), ["id", "name"]);

    let mapped: Vec<User> = query.all_as(&database).await.expect("map users");
    assert_eq!(
        mapped[0],
        User {
            id: 1,
            name: "Ana".to_owned()
        }
    );

    let raw: User = Elephant::new()
        .raw("SELECT id, name FROM m04_star_users WHERE id = $1")
        .bind(3)
        .one_as(&database)
        .await
        .expect("raw query into a struct");
    assert_eq!(raw.name, "Carla");

    let raw_row: Row = Elephant::new()
        .raw("SELECT 1 AS one")
        .one(&database)
        .await
        .expect("raw row");
    assert_eq!(raw_row.get::<i32, _>("one"), Ok(1));
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn aggregates_over_no_rows_and_unmatched_outer_joins_are_null() {
    let database = database(2).await;
    let (users, posts) = blog(&database, "m04_null").await;
    run(&database, "INSERT INTO m04_null_users VALUES (4, 'Davi')").await;

    let empty_sum = Elephant::new()
        .select(sum(&posts.id))
        .from(posts.table.clone())
        .where_(posts.id.gt(100));
    let plain = empty_sum.one(&database).await;
    assert!(matches!(
        plain,
        Err(Error::Decode(DecodeError::UnexpectedNull { .. }))
    ));
    let nullable: Option<i64> = empty_sum.one_as(&database).await.expect("nullable sum");
    assert_eq!(nullable, None);

    let without_posts: Vec<(String, Option<i32>)> = Elephant::new()
        .select((&users.name, &posts.id))
        .from(users.table.clone())
        .left_join(posts.table.clone(), posts.user_id.eq(&users.id))
        .where_(posts.id.is_null())
        .all_as(&database)
        .await
        .expect("left join");
    assert_eq!(without_posts, vec![("Davi".to_owned(), None)]);
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn the_same_query_runs_on_every_executor() {
    let database = database(2).await;
    let (users, _) = blog(&database, "m04_executors").await;
    let query = Elephant::new()
        .select(count(&users.id))
        .from(users.table.clone());

    assert_eq!(query.one(&database).await.ok(), Some(3));

    let mut pooled = database.acquire().await.expect("acquire");
    assert_eq!(query.one(&mut pooled).await.ok(), Some(3));
    drop(pooled);

    let mut connection = Connection::connect(&database_url()).await.expect("connect");
    assert_eq!(query.one(&mut connection).await.ok(), Some(3));

    let mut transaction = database.transaction().await.expect("begin");
    assert_eq!(query.one(&mut transaction).await.ok(), Some(3));
    let mut savepoint = transaction.savepoint().await.expect("savepoint");
    assert_eq!(query.one(&mut savepoint).await.ok(), Some(3));
    savepoint.release().await.expect("release");
    transaction.commit().await.expect("commit");

    let mut dedicated = connection
        .transaction()
        .await
        .expect("begin on a connection");
    assert_eq!(query.one(&mut dedicated).await.ok(), Some(3));
    dedicated.rollback().await.expect("rollback");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires PostgreSQL"]
async fn more_tasks_than_connections_all_succeed() {
    let database = database(3).await;
    let mut tasks = Vec::new();
    for task in 0..40_i32 {
        let database = database.clone();
        tasks.push(tokio::spawn(async move {
            Elephant::new()
                .raw("SELECT $1::integer + 1, pg_sleep(0.01)::text")
                .bind(task)
                .one_as::<(i32, String), _>(&database)
                .await
                .map(|(value, _)| value)
        }));
    }
    for (task, handle) in (0..40).zip(tasks) {
        assert_eq!(handle.await.expect("task").expect("query"), task + 1);
    }
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn acquire_times_out_while_every_connection_is_in_use() {
    let database = Database::connect(
        PoolOptions::new()
            .max_connections(1)
            .acquire_timeout(Duration::from_millis(100)),
        &database_url(),
    )
    .await
    .expect("connect");
    let _held = database.acquire().await.expect("first acquire");

    let result = database.acquire().await;
    assert!(matches!(
        result,
        Err(Error::Pool(PoolError::AcquireTimeout { .. }))
    ));
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn a_terminated_backend_is_replaced() {
    let database = database(1).await;
    let pid_query = Elephant::new().raw("SELECT pg_backend_pid()");
    let first: i32 = pid_query.one_as(&database).await.expect("first pid");

    let mut admin = Connection::connect(&database_url()).await.expect("connect");
    Elephant::new()
        .raw("SELECT pg_terminate_backend($1)")
        .bind(first)
        .one(&mut admin)
        .await
        .expect("terminate");
    tokio::time::sleep(Duration::from_millis(200)).await;

    let second: i32 = pid_query
        .one_as(&database)
        .await
        .expect("query after terminate");
    assert_ne!(first, second);
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn transactions_commit_roll_back_and_roll_back_when_dropped() {
    let database = database(1).await;
    let accounts = table(&database, "m04_accounts", "id integer PRIMARY KEY").await;
    let id = accounts.column::<i32>("id");
    let ids = || {
        Elephant::new()
            .select(&id)
            .from(accounts.clone())
            .order_by(id.asc())
    };
    let insert = |value: i32| {
        Elephant::new()
            .raw("INSERT INTO m04_accounts VALUES ($1)")
            .bind(value)
    };

    let mut committed = database.transaction().await.expect("begin");
    insert(1).execute(&mut committed).await.expect("insert 1");
    insert(2).execute(&mut committed).await.expect("insert 2");
    assert_eq!(ids().all(&mut committed).await.ok(), Some(vec![1, 2]));
    committed.commit().await.expect("commit");

    let mut rolled_back = database.transaction().await.expect("begin");
    insert(3).execute(&mut rolled_back).await.expect("insert 3");
    rolled_back.rollback().await.expect("rollback");

    let mut dropped = database.transaction().await.expect("begin");
    insert(4).execute(&mut dropped).await.expect("insert 4");
    drop(dropped);

    // One connection: the pool reuses the session the dropped transaction
    // left, which must not see or keep row 4.
    assert_eq!(ids().all(&database).await.ok(), Some(vec![1, 2]));

    let mut connection = Connection::connect(&database_url()).await.expect("connect");
    let dedicated = connection.transaction().await.expect("begin");
    drop(dedicated);
    insert(5)
        .execute(&mut connection)
        .await
        .expect("insert outside");
    let mut other = Connection::connect(&database_url()).await.expect("connect");
    assert_eq!(ids().all(&mut other).await.ok(), Some(vec![1, 2, 5]));
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn committing_an_aborted_transaction_reports_the_rollback() {
    let database = database(1).await;
    let mut transaction = database.transaction().await.expect("begin");
    let failed = Elephant::new()
        .raw("SELECT 1 / 0")
        .one(&mut transaction)
        .await;
    assert_eq!(
        failed
            .err()
            .and_then(|error| error.as_database_error().map(|e| e.code().to_owned())),
        Some("22012".to_owned())
    );

    let result = transaction.commit().await;
    assert!(matches!(
        result,
        Err(Error::Transaction(TransactionError::RolledBack))
    ));
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn nested_savepoints() {
    let database = database(1).await;
    let items = table(&database, "m04_items", "id integer PRIMARY KEY").await;
    let id = items.column::<i32>("id");
    let insert = |value: i32| {
        Elephant::new()
            .raw("INSERT INTO m04_items VALUES ($1)")
            .bind(value)
    };

    let mut transaction = database.transaction().await.expect("begin");
    insert(1).execute(&mut transaction).await.expect("insert 1");
    {
        let mut outer = transaction.savepoint().await.expect("outer savepoint");
        insert(2).execute(&mut outer).await.expect("insert 2");
        {
            let mut inner = outer.savepoint().await.expect("inner savepoint");
            insert(3).execute(&mut inner).await.expect("insert 3");
            inner.rollback().await.expect("rollback inner");
        }
        {
            let mut failing = outer.savepoint().await.expect("savepoint");
            let duplicate = insert(1).execute(&mut failing).await;
            assert_eq!(
                duplicate
                    .err()
                    .and_then(|error| error.as_database_error().map(|e| e.code().to_owned())),
                Some("23505".to_owned())
            );
            failing.rollback().await.expect("recover from the error");
        }
        {
            let mut dropped = outer.savepoint().await.expect("savepoint");
            insert(4).execute(&mut dropped).await.expect("insert 4");
        }
        insert(5).execute(&mut outer).await.expect("insert 5");
        outer.release().await.expect("release outer");
    }
    transaction.commit().await.expect("commit");

    let stored = Elephant::new()
        .select(&id)
        .from(items)
        .order_by(id.asc())
        .all(&database)
        .await
        .expect("read back");
    assert_eq!(stored, vec![1, 2, 5]);
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn transaction_modes_are_applied() {
    let database = database(1).await;
    let setting = |name: &str| Elephant::new().raw(format!("SHOW {name}"));

    let mut transaction = database
        .transaction_with(
            TransactionOptions::new()
                .isolation(IsolationLevel::Serializable)
                .read_only()
                .deferrable(),
        )
        .await
        .expect("begin");
    for (name, expected) in [
        ("transaction_isolation", "serializable"),
        ("transaction_read_only", "on"),
        ("transaction_deferrable", "on"),
    ] {
        let value: String = setting(name)
            .one_as(&mut transaction)
            .await
            .expect("show setting");
        assert_eq!(value, expected, "{name}");
    }
    let write = Elephant::new()
        .raw("CREATE TABLE m04_read_only_violation (id integer)")
        .execute(&mut transaction)
        .await;
    assert_eq!(
        write
            .err()
            .and_then(|error| error.as_database_error().map(|e| e.code().to_owned())),
        Some("25006".to_owned())
    );
    transaction.rollback().await.expect("rollback");

    for (level, expected) in [
        (IsolationLevel::ReadCommitted, "read committed"),
        (IsolationLevel::RepeatableRead, "repeatable read"),
    ] {
        let mut transaction = database
            .transaction_with(TransactionOptions::new().isolation(level))
            .await
            .expect("begin");
        let value: String = setting("transaction_isolation")
            .one_as(&mut transaction)
            .await
            .expect("show");
        assert_eq!(value, expected);
        transaction.commit().await.expect("commit");
    }
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn serializable_conflicts_are_serialization_failures() {
    let database = database(2).await;
    table(
        &database,
        "m04_ledger",
        "class integer NOT NULL, value integer NOT NULL",
    )
    .await;
    run(&database, "INSERT INTO m04_ledger VALUES (1, 10), (2, 20)").await;
    let serializable = TransactionOptions::new().isolation(IsolationLevel::Serializable);
    let total = |class: i32| {
        Elephant::new()
            .raw("SELECT sum(value)::integer FROM m04_ledger WHERE class = $1")
            .bind(class)
    };
    let insert = |class: i32, value: i32| {
        Elephant::new()
            .raw("INSERT INTO m04_ledger VALUES ($1, $2)")
            .bind(class)
            .bind(value)
    };

    let mut first = database
        .transaction_with(serializable)
        .await
        .expect("begin");
    let mut second = database
        .transaction_with(serializable)
        .await
        .expect("begin");
    let a: i32 = total(1).one_as(&mut first).await.expect("read class 1");
    let b: i32 = total(2).one_as(&mut second).await.expect("read class 2");
    insert(2, a)
        .execute(&mut first)
        .await
        .expect("write class 2");
    insert(1, b)
        .execute(&mut second)
        .await
        .expect("write class 1");
    first.commit().await.expect("first commit");

    let error = second
        .commit()
        .await
        .expect_err("the second commit conflicts");
    assert!(
        error
            .as_database_error()
            .is_some_and(|error| error.is_serialization_failure()),
        "{error}"
    );
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn minimum_connections_are_opened_and_closing_is_graceful() {
    let application = "elephant_m04_min_connections";
    let base = database_url();
    let separator = if base.contains('?') { '&' } else { '?' };
    let url = format!("{base}{separator}application_name={application}");
    let database = Database::connect(
        PoolOptions::new().min_connections(2).max_connections(4),
        &url,
    )
    .await
    .expect("connect");
    let sessions = || {
        Elephant::new()
            .raw("SELECT count(*) FROM pg_stat_activity WHERE application_name = $1")
            .bind(application)
    };
    let mut observer = Connection::connect(&database_url()).await.expect("connect");
    assert_eq!(
        sessions().one_as::<i64, _>(&mut observer).await.ok(),
        Some(2)
    );

    let mut in_use = database.acquire().await.expect("acquire");
    database.close().await;
    assert!(matches!(
        database.acquire().await,
        Err(Error::Pool(PoolError::Closed))
    ));

    // The statement in flight keeps its connection until it is returned.
    assert_eq!(
        Elephant::new()
            .raw("SELECT 1")
            .one_as::<i32, _>(&mut in_use)
            .await
            .ok(),
        Some(1)
    );
    drop(in_use);
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(
        sessions().one_as::<i64, _>(&mut observer).await.ok(),
        Some(0)
    );
}

fn _execution_futures_are_send(database: &Database, users: &Table) {
    fn assert_send<T: Send>(_: T) {}
    let query = Elephant::new().select_all().from(users.clone());
    assert_send(query.all(database));
    assert_send(database.transaction());
    assert_send(database.acquire());
}
