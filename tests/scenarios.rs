//! Scenarios of a web API using Elephant through a pool: the common paths
//! of a handler, and the specific situations a test of such an API ran
//! into. Each scenario works in its own PostgreSQL schema, set as the
//! pool's `search_path`, so scenarios run in parallel without sharing rows.

use std::path::{Path, PathBuf};
use std::time::Duration;

use elephant::migration::{Migrations, Migrator, split_statements};
use elephant::{
    ConnectOptions, Connection, Database, Elephant, Error, Json, PgNewtype, PoolOptions, Table,
    TransactionError, count, excluded,
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PgNewtype)]
pub struct UserId(i64);

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    pub theme: String,
    pub beta: bool,
}

#[derive(Clone, Debug, PartialEq, Table)]
#[table(name = "users")]
pub struct User {
    #[column(primary_key, identity)]
    pub id: UserId,
    #[column(unique)]
    pub email: String,
    pub name: String,
    pub profile: Option<serde_json::Value>,
    pub settings: Json<Settings>,
    pub deleted_at: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Table)]
#[table(name = "posts")]
pub struct Post {
    #[column(primary_key, identity)]
    pub id: i64,
    #[column(references = "users.id")]
    pub user_id: UserId,
    pub title: String,
    pub score: i32,
}

#[derive(Clone, Debug, PartialEq, Table)]
#[table(name = "accounts")]
pub struct Account {
    #[column(primary_key)]
    pub id: i64,
    pub balance: i64,
}

const SCHEMA: &str = "
    CREATE TABLE users (
        id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
        email text NOT NULL UNIQUE,
        name text NOT NULL,
        profile json,
        settings jsonb NOT NULL DEFAULT '{\"theme\": \"light\", \"beta\": false}',
        deleted_at bigint
    );
    CREATE TABLE posts (
        id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
        user_id bigint NOT NULL REFERENCES users (id),
        title text NOT NULL,
        score integer NOT NULL DEFAULT 0
    );
    CREATE TABLE accounts (
        id bigint PRIMARY KEY,
        balance bigint NOT NULL CHECK (balance >= 0)
    );
";

fn url() -> String {
    std::env::var("ELEPHANT_TEST_DATABASE_URL")
        .expect("set ELEPHANT_TEST_DATABASE_URL to run PostgreSQL tests")
}

/// One scenario's schema and a pool whose sessions use it.
struct Scenario {
    db: Database,
    schema: String,
}

impl Scenario {
    /// A fresh schema `scn_<name>` with the API's tables.
    async fn new(name: &str, connections: usize) -> Self {
        let scenario = Self::empty(name, connections).await;
        let mut connection = scenario.connect().await;
        script(&mut connection, SCHEMA)
            .await
            .expect("create the tables");
        scenario
    }

    /// A fresh, empty schema `scn_<name>`.
    async fn empty(name: &str, connections: usize) -> Self {
        let schema = format!("scn_{name}");
        let mut admin = Connection::connect(&url()).await.expect("connect");
        script(
            &mut admin,
            &format!("DROP SCHEMA IF EXISTS {schema} CASCADE; CREATE SCHEMA {schema};"),
        )
        .await
        .expect("create the schema");
        let db = Database::connect_with(
            PoolOptions::new()
                .max_connections(connections)
                .acquire_timeout(Duration::from_secs(10)),
            options(&schema),
        )
        .await
        .expect("connect the pool");
        Self { db, schema }
    }

    /// A connection outside the pool, in the scenario's schema.
    async fn connect(&self) -> Connection {
        Connection::connect_with(&options(&self.schema))
            .await
            .expect("connect")
    }

    async fn finish(self) {
        let mut admin = Connection::connect(&url()).await.expect("connect");
        script(&mut admin, &format!("DROP SCHEMA {} CASCADE", self.schema))
            .await
            .expect("drop the schema");
    }
}

/// Runs each statement of a script.
async fn script(connection: &mut Connection, sql: &str) -> Result<(), Error> {
    let split = split_statements(sql);
    for statement in split.statements.into_iter().chain(split.remainder) {
        Elephant::new()
            .raw(statement)
            .execute(&mut *connection)
            .await?;
    }
    Ok(())
}

fn options(schema: &str) -> ConnectOptions {
    url()
        .parse::<ConnectOptions>()
        .expect("a valid URL")
        .session_parameter("search_path", schema)
}

async fn create_user(db: &Database, email: &str, name: &str) -> Result<User, Error> {
    Elephant::new()
        .insert_into(User::table())
        .values((User::email.set(email), User::name.set(name)))
        .returning_all()
        .one_as::<User, _>(db)
        .await
}

async fn find_user(db: &Database, id: UserId) -> Result<Option<User>, Error> {
    Elephant::new()
        .select_all()
        .from(User::table())
        .where_(User::id.eq(id).and(User::deleted_at.is_null()))
        .optional_as::<User, _>(db)
        .await
}

async fn create_posts(db: &Database, user: UserId, titles: &[&str]) -> Result<(), Error> {
    for (score, title) in (1..).zip(titles) {
        Elephant::new()
            .insert_into(Post::table())
            .values((
                Post::user_id.set(user),
                Post::title.set(*title),
                Post::score.set(score),
            ))
            .execute(db)
            .await?;
    }
    Ok(())
}

// --- Common paths -------------------------------------------------------

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn create_read_update_and_delete_a_resource() -> Result<(), Error> {
    let scenario = Scenario::new("crud", 2).await;
    let db = &scenario.db;

    let ana = create_user(db, "ana@example.com", "Ana").await?;
    assert_eq!(
        ana.settings,
        Json(Settings {
            theme: "light".into(),
            beta: false
        })
    );
    assert_eq!(find_user(db, ana.id).await?, Some(ana.clone()));
    assert_eq!(find_user(db, UserId(i64::MAX)).await?, None, "a 404");

    let renamed: User = Elephant::new()
        .update(User::table())
        .set(User::name.set("Ana Maria"))
        .where_(User::id.eq(ana.id))
        .returning_all()
        .one_as::<User, _>(db)
        .await?;
    assert_eq!(renamed.name, "Ana Maria");
    assert_eq!(renamed.email, ana.email);

    let soft_deleted = Elephant::new()
        .update(User::table())
        .set(User::deleted_at.set(Some(1_700_000_000)))
        .where_(User::id.eq(ana.id))
        .execute(db)
        .await?;
    assert_eq!(soft_deleted, 1);
    assert_eq!(find_user(db, ana.id).await?, None);

    let deleted = Elephant::new()
        .delete_from(User::table())
        .where_(User::id.eq(ana.id))
        .execute(db)
        .await?;
    assert_eq!(deleted, 1);
    let deleted_again = Elephant::new()
        .delete_from(User::table())
        .where_(User::id.eq(ana.id))
        .execute(db)
        .await?;
    assert_eq!(deleted_again, 0);
    scenario.finish().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn list_a_collection_one_page_at_a_time() -> Result<(), Error> {
    let scenario = Scenario::new("pagination", 2).await;
    let db = &scenario.db;
    for index in 1..=25 {
        create_user(db, &format!("user{index:02}@example.com"), "user").await?;
    }

    let page = |number: u64| {
        Elephant::new()
            .select_all()
            .from(User::table())
            .order_by(User::email.asc())
            .limit(10)
            .offset(number * 10)
    };
    let emails = |users: Vec<User>| users.into_iter().map(|user| user.email).collect::<Vec<_>>();
    let first = emails(page(0).all_as::<User, _>(db).await?);
    let last = emails(page(2).all_as::<User, _>(db).await?);
    let beyond = page(3).all_as::<User, _>(db).await?;
    assert_eq!(first.len(), 10);
    assert_eq!(first[0], "user01@example.com");
    assert_eq!(
        last,
        (21..=25)
            .map(|index| format!("user{index}@example.com"))
            .collect::<Vec<_>>()
    );
    assert!(beyond.is_empty());

    let total: i64 = Elephant::new()
        .select(count(User::id))
        .from(User::table())
        .one_as::<i64, _>(db)
        .await?;
    assert_eq!(total, 25);
    scenario.finish().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn constraint_violations_become_client_errors() -> Result<(), Error> {
    let scenario = Scenario::new("constraints", 1).await;
    let db = &scenario.db;
    let ana = create_user(db, "ana@example.com", "Ana").await?;

    let duplicate = create_user(db, "ana@example.com", "Other Ana")
        .await
        .unwrap_err();
    let database = duplicate.as_database_error().expect("a server error");
    assert_eq!(database.code(), "23505", "unique_violation, a 409");
    assert_eq!(database.constraint(), Some("users_email_key"));

    let orphan = create_posts(db, UserId(i64::MAX), &["nobody's"])
        .await
        .unwrap_err();
    assert_eq!(
        orphan.as_database_error().map(|error| error.code()),
        Some("23503")
    );

    // The failed statements left the pool's only connection usable.
    assert_eq!(
        find_user(db, ana.id).await?.map(|user| user.name),
        Some("Ana".into())
    );
    scenario.finish().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn a_transfer_commits_or_leaves_nothing() -> Result<(), Error> {
    let scenario = Scenario::new("transfer", 2).await;
    let db = &scenario.db;
    Elephant::new()
        .insert_into(Account::table())
        .values_many([
            (Account::id.set(1), Account::balance.set(100)),
            (Account::id.set(2), Account::balance.set(0)),
        ])
        .execute(db)
        .await?;
    let balances = || async {
        Elephant::new()
            .select(Account::balance)
            .from(Account::table())
            .order_by(Account::id.asc())
            .all_as::<i64, _>(db)
            .await
    };
    let transfer = |amount: i64| async move {
        let mut transaction = db.transaction().await?;
        for (id, change) in [(2, amount), (1, -amount)] {
            Elephant::new()
                .update(Account::table())
                .set(Account::balance.set(Account::balance.add(change)))
                .where_(Account::id.eq(id))
                .execute(&mut transaction)
                .await?;
        }
        transaction.commit().await
    };

    transfer(30).await?;
    assert_eq!(balances().await?, [70, 30]);

    // The debit breaks the CHECK after the credit ran: nothing is kept.
    let error = transfer(500).await.unwrap_err();
    assert_eq!(
        error.as_database_error().map(|error| error.code()),
        Some("23514")
    );
    assert_eq!(balances().await?, [70, 30]);

    // A transaction dropped without commit, as on an early return.
    {
        let mut transaction = db.transaction().await?;
        Elephant::new()
            .delete_from(Account::table())
            .all_rows()
            .execute(&mut transaction)
            .await?;
    }
    assert_eq!(balances().await?, [70, 30]);
    scenario.finish().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn a_join_with_aggregates_counts_parents_without_children() -> Result<(), Error> {
    let scenario = Scenario::new("join", 2).await;
    let db = &scenario.db;
    let ana = create_user(db, "ana@example.com", "Ana").await?;
    let bia = create_user(db, "bia@example.com", "Bia").await?;
    create_user(db, "caio@example.com", "Caio").await?;
    create_posts(db, ana.id, &["a", "b", "c"]).await?;
    create_posts(db, bia.id, &["d"]).await?;

    let per_user: Vec<(String, i64, Option<i32>)> = Elephant::new()
        .select((User::name, count(Post::id), elephant::max(Post::score)))
        .from(User::table())
        .left_join(Post::table(), Post::user_id.eq(User::id))
        .group_by(User::name)
        .order_by(User::name.asc())
        .all_as::<(String, i64, Option<i32>), _>(db)
        .await?;
    assert_eq!(
        per_user,
        [
            ("Ana".to_owned(), 3, Some(3)),
            ("Bia".to_owned(), 1, Some(1)),
            ("Caio".to_owned(), 0, None),
        ]
    );

    let titles_with_authors: Vec<(String, String)> = Elephant::new()
        .select((Post::title, User::name))
        .from(Post::table())
        .inner_join(User::table(), User::id.eq(Post::user_id))
        .where_(Post::score.gte(2))
        .order_by(Post::title.asc())
        .all_as::<(String, String), _>(db)
        .await?;
    assert_eq!(
        titles_with_authors,
        [
            ("b".to_owned(), "Ana".to_owned()),
            ("c".to_owned(), "Ana".to_owned())
        ]
    );
    scenario.finish().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn a_list_with_its_children_takes_two_queries() -> Result<(), Error> {
    let scenario = Scenario::new("relations", 2).await;
    let db = &scenario.db;
    let ana = create_user(db, "ana@example.com", "Ana").await?;
    let bia = create_user(db, "bia@example.com", "Bia").await?;
    create_posts(db, ana.id, &["first", "second"]).await?;

    let users: Vec<User> = Elephant::new()
        .select_all()
        .from(User::table())
        .order_by(User::id.asc())
        .all_as::<User, _>(db)
        .await?;
    let mut posts = Elephant::new()
        .select_all()
        .from(Post::table())
        .order_by(Post::score.desc())
        .for_keys(&Post::user_id, users.iter().map(|user| user.id))
        .all_as::<Post>(db)
        .await?;
    let response: Vec<(String, Vec<String>)> = users
        .iter()
        .map(|user| {
            let titles = posts
                .take(&user.id)
                .into_iter()
                .map(|post| post.title)
                .collect();
            (user.name.clone(), titles)
        })
        .collect();
    assert_eq!(
        response,
        [
            (
                "Ana".to_owned(),
                vec!["second".to_owned(), "first".to_owned()]
            ),
            ("Bia".to_owned(), vec![]),
        ]
    );
    assert_eq!(bia.name, "Bia");
    scenario.finish().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn an_upsert_keeps_the_existing_row() -> Result<(), Error> {
    let scenario = Scenario::new("upsert", 1).await;
    let db = &scenario.db;
    let upsert = |name: &'static str| {
        Elephant::new()
            .insert_into(User::table())
            .values((User::email.set("ana@example.com"), User::name.set(name)))
            .on_conflict(&User::email)
            .do_update(User::name.set(excluded(&User::name)))
            .returning(User::id)
    };
    let first = upsert("Ana").one_as::<UserId, _>(db).await?;
    let second = upsert("Ana Maria").one_as::<UserId, _>(db).await?;
    assert_eq!(first, second);
    assert_eq!(
        find_user(db, first).await?.map(|user| user.name),
        Some("Ana Maria".into())
    );
    scenario.finish().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn json_and_jsonb_columns_round_trip() -> Result<(), Error> {
    let scenario = Scenario::new("json", 1).await;
    let db = &scenario.db;
    let profile = serde_json::json!({"bio": "olá", "links": ["a", "b"], "age": null});
    let settings = Json(Settings {
        theme: "dark".into(),
        beta: true,
    });
    let created: User = Elephant::new()
        .insert_into(User::table())
        .values((
            User::email.set("ana@example.com"),
            User::name.set("Ana"),
            User::profile.set(Some(profile.clone())),
            User::settings.set(settings.clone()),
        ))
        .returning_all()
        .one_as::<User, _>(db)
        .await?;
    assert_eq!(created.profile, Some(profile.clone()), "a json column");
    assert_eq!(created.settings, settings, "a jsonb column");

    let profiles: Vec<serde_json::Value> = Elephant::new()
        .raw("SELECT profile FROM users WHERE profile IS NOT NULL")
        .all_as::<serde_json::Value, _>(db)
        .await?;
    assert_eq!(profiles, [profile]);
    scenario.finish().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn concurrent_handlers_share_a_small_pool() -> Result<(), Error> {
    let scenario = Scenario::new("concurrency", 4).await;
    let ana = create_user(&scenario.db, "ana@example.com", "Ana").await?;
    let mut handlers = tokio::task::JoinSet::new();
    for index in 0..32 {
        let db = scenario.db.clone();
        handlers.spawn(async move {
            let title = format!("post {index}");
            create_posts(&db, ana.id, &[title.as_str()]).await?;
            let mut transaction = db.transaction().await?;
            let mine: i64 = Elephant::new()
                .select(count(Post::id))
                .from(Post::table())
                .where_(Post::title.eq(title))
                .one_as::<i64, _>(&mut transaction)
                .await?;
            transaction.commit().await?;
            Ok::<i64, Error>(mine)
        });
    }
    while let Some(handler) = handlers.join_next().await {
        assert_eq!(handler.expect("the handler ran")?, 1);
    }
    let total: i64 = Elephant::new()
        .select(count(Post::id))
        .from(Post::table())
        .one_as::<i64, _>(&scenario.db)
        .await?;
    assert_eq!(total, 32);
    scenario.finish().await;
    Ok(())
}

// --- Specific situations ------------------------------------------------

// A request timeout drops the query future while the statement runs. The
// pool's only connection is cleaned up and serves the next request.
#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn a_request_timeout_leaves_the_pool_usable() -> Result<(), Error> {
    let scenario = Scenario::new("timeout", 1).await;
    let db = &scenario.db;
    let sleep = Elephant::new().raw("SELECT pg_sleep(5)");
    let slow = sleep.execute(db);
    assert!(
        tokio::time::timeout(Duration::from_millis(100), slow)
            .await
            .is_err()
    );

    let started = std::time::Instant::now();
    let ana = create_user(db, "ana@example.com", "Ana").await?;
    assert!(
        started.elapsed() < Duration::from_secs(3),
        "the statement was cancelled"
    );
    assert_eq!(
        find_user(db, ana.id).await?.map(|user| user.id),
        Some(ana.id)
    );
    scenario.finish().await;
    Ok(())
}

// An export streams rows inside a transaction and stops early; the
// transaction goes on and commits what it wrote afterwards.
#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn an_export_stops_early_inside_a_transaction() -> Result<(), Error> {
    let scenario = Scenario::new("export", 1).await;
    let db = &scenario.db;
    let ana = create_user(db, "ana@example.com", "Ana").await?;
    Elephant::new()
        .raw("INSERT INTO posts (user_id, title) SELECT $1, 'post ' || g FROM generate_series(1, 400000) AS g")
        .bind(ana.id)
        .execute(db)
        .await?;

    let mut transaction = db.transaction().await?;
    let mut rows = Elephant::new()
        .select_all()
        .from(Post::table())
        .order_by(Post::id.asc())
        .stream_as::<Post>(&mut transaction)
        .await?;
    let mut exported = 0;
    while let Some(post) = rows.next().await? {
        assert_eq!(post.user_id, ana.id);
        exported += 1;
        if exported == 1500 {
            break;
        }
    }
    drop(rows);
    Elephant::new()
        .update(User::table())
        .set(User::name.set("exported"))
        .where_(User::id.eq(ana.id))
        .execute(&mut transaction)
        .await?;
    transaction.commit().await?;
    assert_eq!(
        find_user(db, ana.id).await?.map(|user| user.name),
        Some("exported".into())
    );
    scenario.finish().await;
    Ok(())
}

// A deploy changes a table while the API keeps serving: cached statements
// whose result columns changed are prepared again, outside transactions
// without the request seeing an error.
#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn requests_survive_a_schema_change() -> Result<(), Error> {
    let scenario = Scenario::new("schema_change", 1).await;
    let db = &scenario.db;
    let ana = create_user(db, "ana@example.com", "Ana").await?;
    let list = || async {
        Elephant::new()
            .select_all()
            .from(User::table())
            .all(db)
            .await
            .map(|rows| rows.len())
    };
    assert_eq!(list().await?, 1);

    let mut deploy = scenario.connect().await;
    script(&mut deploy, "ALTER TABLE users ADD COLUMN nickname text").await?;
    assert_eq!(list().await?, 1, "SELECT * now has another column");
    let found = find_user(db, ana.id).await?;
    assert_eq!(found.map(|user| user.email), Some(ana.email.clone()));

    script(&mut deploy, "ALTER TABLE users DROP COLUMN nickname").await?;
    let mut transaction = db.transaction().await?;
    let error = Elephant::new()
        .select_all()
        .from(User::table())
        .all(&mut transaction)
        .await
        .unwrap_err();
    assert_eq!(
        error.as_database_error().map(|error| error.code()),
        Some("0A000")
    );
    assert!(matches!(
        transaction.commit().await,
        Err(Error::Transaction(TransactionError::RolledBack))
    ));
    assert_eq!(list().await?, 1, "the retried transaction would succeed");
    scenario.finish().await;
    Ok(())
}

fn migrations(name: &str) -> PathBuf {
    let directory = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("scenarios")
        .join(name);
    let _ = std::fs::remove_dir_all(&directory);
    let write = |id: &str, sql: &str| {
        std::fs::create_dir_all(directory.join(id)).expect("create the migration");
        std::fs::write(directory.join(id).join("up.sql"), sql).expect("write the migration");
    };
    write("1_tables", SCHEMA);
    write(
        "2_seed",
        "INSERT INTO users (email, name) SELECT 'user' || g || '@example.com', 'user' FROM generate_series(1, 2000) AS g;",
    );
    write(
        "3_index",
        "-- elephant:no-transaction\nCREATE INDEX CONCURRENTLY users_name ON users (name);",
    );
    directory
}

// Several instances of the API start together and each runs the
// migrations, one of which builds an index concurrently. Exactly one
// applies them; the others wait for it and then serve requests.
#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn instances_starting_together_migrate_once() -> Result<(), Error> {
    let scenario = Scenario::empty("deploy", 1).await;
    let migrator = Migrator::new(Migrations::from_directory(migrations("deploy")).expect("read"))
        .table("scn_deploy_migrations")
        .lock_timeout(Duration::from_secs(30));

    let start = |_: usize| {
        let migrator = migrator.clone();
        let options = options(&scenario.schema);
        async move {
            let db = Database::connect_with(PoolOptions::new().max_connections(2), options).await?;
            let mut connection = db.acquire().await?;
            let report = migrator
                .run(&mut connection)
                .await
                .unwrap_or_else(|error| panic!("an instance failed to migrate: {error}"));
            drop(connection);
            let users: i64 = Elephant::new()
                .select(count(User::id))
                .from(User::table())
                .one_as::<i64, _>(&db)
                .await?;
            Ok::<(usize, i64), Error>((report.applied.len(), users))
        }
    };
    let instances = tokio::join!(start(0), start(1), start(2), start(3));
    let mut applied = Vec::new();
    for instance in [instances.0, instances.1, instances.2, instances.3] {
        let (count, users) = instance?;
        assert_eq!(users, 2000);
        applied.push(count);
    }
    applied.sort();
    assert_eq!(applied, [0, 0, 0, 3]);

    let mut check = scenario.connect().await;
    let valid: bool = Elephant::new()
        .raw("SELECT indisvalid FROM pg_index WHERE indexrelid = 'users_name'::regclass")
        .one_as::<bool, _>(&mut check)
        .await?;
    assert!(valid, "the index was built");
    scenario.finish().await;
    Ok(())
}
