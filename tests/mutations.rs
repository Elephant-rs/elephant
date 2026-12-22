//! Compilation of INSERT, UPDATE and DELETE, without a database.

use elephant::{Column, CompileError, Database, Elephant, PoolOptions, Table, Value, excluded};

struct Users {
    table: Table,
    id: Column<i32>,
    name: Column<String>,
    email: Column<String>,
    active: Column<bool>,
    nickname: Column<Option<String>>,
    age: Column<i32>,
}

fn users() -> Users {
    let table = Table::new("users");
    Users {
        id: table.column("id"),
        name: table.column("name"),
        email: table.column("email"),
        active: table.column("active"),
        nickname: table.column("nickname"),
        age: table.column("age"),
        table,
    }
}

fn sql(query: Result<elephant::CompiledQuery, CompileError>) -> (String, Vec<Value>) {
    let compiled = query.expect("compile");
    (compiled.sql, compiled.parameters)
}

#[test]
fn the_milestone_definition_of_done_upsert() {
    let db = Elephant::new();
    let users = users();
    let created_at = users.table.column::<String>("created_at");

    let query = db
        .insert_into(users.table.clone())
        .values((
            users.name.set("John"),
            users.email.set("john@example.com"),
            users.active.set(true),
        ))
        .on_conflict(&users.email)
        .do_update(users.name.set(excluded(&users.name)))
        .returning((&users.id, &created_at));

    assert_eq!(
        sql(query.to_sql()),
        (
            "INSERT INTO \"users\" (\"name\", \"email\", \"active\") VALUES ($1, $2, $3) \
             ON CONFLICT (\"email\") DO UPDATE SET \"name\" = EXCLUDED.\"name\" \
             RETURNING \"users\".\"id\", \"users\".\"created_at\""
                .to_owned(),
            vec![
                Value::Text("John".to_owned()),
                Value::Text("john@example.com".to_owned()),
                Value::Bool(true)
            ]
        )
    );
}

#[test]
fn insert_one_row() {
    let users = users();
    let query = Elephant::new()
        .insert_into(users.table.clone())
        .values(users.name.set("Ana"));
    assert_eq!(
        sql(query.to_sql()),
        (
            "INSERT INTO \"users\" (\"name\") VALUES ($1)".to_owned(),
            vec![Value::Text("Ana".to_owned())]
        )
    );
}

#[test]
fn insert_several_rows_binds_row_by_row() {
    let users = users();
    let query = Elephant::new()
        .insert_into(users.table.clone())
        .values_many([
            (users.name.set("Ana"), users.active.set(true)),
            (users.name.set("Bruno"), users.active.set(false)),
        ]);
    assert_eq!(
        sql(query.to_sql()),
        (
            "INSERT INTO \"users\" (\"name\", \"active\") VALUES ($1, $2), ($3, $4)".to_owned(),
            vec![
                Value::Text("Ana".to_owned()),
                Value::Bool(true),
                Value::Text("Bruno".to_owned()),
                Value::Bool(false)
            ]
        )
    );
}

#[test]
fn insert_rows_with_different_columns_is_an_error() {
    let users = users();
    let query = Elephant::new()
        .insert_into(users.table.clone())
        .values_many([
            (users.name.set("Ana"), users.active.set(true)),
            (users.active.set(false), users.name.set("Bruno")),
        ]);
    assert_eq!(
        query.to_sql(),
        Err(CompileError::InconsistentInsertRow { row: 1 })
    );

    let different_count = Elephant::new()
        .insert_into(users.table.clone())
        .values_many(vec![
            vec![users.name.set("Ana")],
            vec![users.name.set("Bruno"), users.active.set(true)],
        ]);
    assert_eq!(
        different_count.to_sql(),
        Err(CompileError::InconsistentInsertRow { row: 1 })
    );
}

#[test]
fn insert_without_rows_is_an_error() {
    let users = users();
    let query = Elephant::new()
        .insert_into(users.table.clone())
        .values_many(Vec::<elephant::Assignment>::new());
    assert_eq!(query.to_sql(), Err(CompileError::EmptyInsert));
}

#[test]
fn insert_default_values() {
    let query = Elephant::new()
        .insert_into(Table::new("audit_log"))
        .default_values();
    assert_eq!(
        sql(query.to_sql()),
        (
            "INSERT INTO \"audit_log\" DEFAULT VALUES".to_owned(),
            vec![]
        )
    );
}

#[test]
fn insert_select_numbers_parameters_globally() {
    let db = Elephant::new();
    let users = users();
    let archive = Table::new("archived_users");
    let archived_id = archive.column::<i32>("id");
    let archived_name = archive.column::<String>("name");

    let query = db
        .insert_into(archive.clone())
        .columns((&archived_id, &archived_name))
        .select(
            db.select((&users.id, &users.name))
                .from(users.table.clone())
                .where_(users.active.eq(false).and(users.age.gt(30))),
        )
        .on_conflict_do_nothing()
        .returning(archived_id.alias("archived"));
    let (text, parameters) = sql(query.to_sql());
    assert_eq!(
        text,
        "INSERT INTO \"archived_users\" (\"id\", \"name\") \
         SELECT \"users\".\"id\", \"users\".\"name\" FROM \"users\" \
         WHERE \"users\".\"active\" = $1 AND \"users\".\"age\" > $2 \
         ON CONFLICT DO NOTHING RETURNING \"archived_users\".\"id\" AS \"archived\""
    );
    assert_eq!(parameters, vec![Value::Bool(false), Value::Int4(30)]);
}

#[test]
fn update_with_one_and_several_assignments() {
    let users = users();
    let one = Elephant::new()
        .update(users.table.clone())
        .set(users.active.set(false))
        .where_(users.id.eq(10));
    assert_eq!(
        sql(one.to_sql()),
        (
            "UPDATE \"users\" SET \"active\" = $1 WHERE \"users\".\"id\" = $2".to_owned(),
            vec![Value::Bool(false), Value::Int4(10)]
        )
    );

    let several = Elephant::new()
        .update(users.table.clone())
        .set((users.active.set(false), users.name.set("Anonymous")))
        .where_(users.id.eq(10));
    assert_eq!(
        sql(several.to_sql()).0,
        "UPDATE \"users\" SET \"active\" = $1, \"name\" = $2 WHERE \"users\".\"id\" = $3"
    );
}

#[test]
fn update_from_another_column_creates_no_binding() {
    let users = users();
    let query = Elephant::new()
        .update(users.table.clone())
        .set(users.name.set(&users.email))
        .all_rows();
    assert_eq!(
        sql(query.to_sql()),
        (
            "UPDATE \"users\" SET \"name\" = \"users\".\"email\"".to_owned(),
            vec![]
        )
    );
}

#[test]
fn update_from() {
    let orders = Table::new("orders");
    let status = orders.column::<String>("status");
    let user_id = orders.column::<i32>("user_id");
    let users = users();
    let banned = users.table.column::<bool>("banned");

    let query = Elephant::new()
        .update(orders.clone())
        .set(status.set("cancelled"))
        .from(users.table.clone())
        .where_(user_id.eq(&users.id).and(banned.eq(true)));
    assert_eq!(
        sql(query.to_sql()),
        (
            "UPDATE \"orders\" SET \"status\" = $1 FROM \"users\" \
             WHERE \"orders\".\"user_id\" = \"users\".\"id\" AND \"users\".\"banned\" = $2"
                .to_owned(),
            vec![Value::Text("cancelled".to_owned()), Value::Bool(true)]
        )
    );
}

#[test]
fn delete_and_delete_using() {
    let users = users();
    let delete = Elephant::new()
        .delete_from(users.table.clone())
        .where_(users.id.eq(10));
    assert_eq!(
        sql(delete.to_sql()),
        (
            "DELETE FROM \"users\" WHERE \"users\".\"id\" = $1".to_owned(),
            vec![Value::Int4(10)]
        )
    );

    let sessions = Table::new("sessions");
    let session_user = sessions.column::<i32>("user_id");
    let using = Elephant::new()
        .delete_from(sessions.clone())
        .using(users.table.clone())
        .where_(session_user.eq(&users.id).and(users.active.eq(true)));
    assert_eq!(
        sql(using.to_sql()).0,
        "DELETE FROM \"sessions\" USING \"users\" \
         WHERE \"sessions\".\"user_id\" = \"users\".\"id\" AND \"users\".\"active\" = $1"
    );
}

#[test]
fn affecting_every_row_is_explicit() {
    let users = users();
    let delete = Elephant::new().delete_from(users.table.clone()).all_rows();
    assert_eq!(sql(delete.to_sql()).0, "DELETE FROM \"users\"");

    let update = Elephant::new()
        .update(users.table.clone())
        .set(users.active.set(false))
        .all_rows();
    assert_eq!(
        sql(update.to_sql()).0,
        "UPDATE \"users\" SET \"active\" = $1"
    );
}

#[test]
fn returning_a_column_a_tuple_an_alias_and_everything() {
    let users = users();
    let db = Elephant::new();
    let delete = || db.delete_from(users.table.clone()).where_(users.id.eq(1));

    assert_eq!(
        sql(delete().returning(&users.id).to_sql()).0,
        "DELETE FROM \"users\" WHERE \"users\".\"id\" = $1 RETURNING \"users\".\"id\""
    );
    assert_eq!(
        sql(delete().returning((&users.id, &users.name)).to_sql()).0,
        "DELETE FROM \"users\" WHERE \"users\".\"id\" = $1 \
         RETURNING \"users\".\"id\", \"users\".\"name\""
    );
    assert_eq!(
        sql(delete().returning(users.name.alias("removed")).to_sql()).0,
        "DELETE FROM \"users\" WHERE \"users\".\"id\" = $1 \
         RETURNING \"users\".\"name\" AS \"removed\""
    );
    assert_eq!(
        sql(db
            .update(users.table.clone())
            .set(users.age.set(&users.age))
            .where_(users.id.eq(1))
            .returning_all()
            .to_sql())
        .0,
        "UPDATE \"users\" SET \"age\" = \"users\".\"age\" WHERE \"users\".\"id\" = $1 RETURNING *"
    );
}

#[test]
fn on_conflict_variants() {
    let db = Elephant::new();
    let users = users();
    let insert = || {
        db.insert_into(users.table.clone())
            .values((users.email.set("a@b.c"), users.name.set("A")))
    };

    assert_eq!(
        sql(insert().on_conflict_do_nothing().to_sql()).0,
        "INSERT INTO \"users\" (\"email\", \"name\") VALUES ($1, $2) ON CONFLICT DO NOTHING"
    );
    assert_eq!(
        sql(insert().on_conflict(&users.email).do_nothing().to_sql()).0,
        "INSERT INTO \"users\" (\"email\", \"name\") VALUES ($1, $2) \
         ON CONFLICT (\"email\") DO NOTHING"
    );
    assert_eq!(
        sql(insert()
            .on_conflict_on_constraint("users_email_key")
            .do_nothing()
            .to_sql())
        .0,
        "INSERT INTO \"users\" (\"email\", \"name\") VALUES ($1, $2) \
         ON CONFLICT ON CONSTRAINT \"users_email_key\" DO NOTHING"
    );
    assert_eq!(
        sql(insert()
            .on_conflict((&users.email, &users.name))
            .do_update_where(
                (users.name.set(excluded(&users.name)), users.age.set(0)),
                users.active.eq(true)
            )
            .to_sql()),
        (
            "INSERT INTO \"users\" (\"email\", \"name\") VALUES ($1, $2) \
             ON CONFLICT (\"email\", \"name\") DO UPDATE SET \"name\" = EXCLUDED.\"name\", \
             \"age\" = $3 WHERE \"users\".\"active\" = $4"
                .to_owned(),
            vec![
                Value::Text("a@b.c".to_owned()),
                Value::Text("A".to_owned()),
                Value::Int4(0),
                Value::Bool(true)
            ]
        )
    );
}

#[test]
fn nullable_columns_write_null_and_compare_with_values() {
    let users = users();
    let query = Elephant::new()
        .update(users.table.clone())
        .set(users.nickname.set(None))
        .where_(users.nickname.eq("old").or(users.nickname.is_null()));
    assert_eq!(
        sql(query.to_sql()),
        (
            "UPDATE \"users\" SET \"nickname\" = $1 \
             WHERE \"users\".\"nickname\" = $2 OR \"users\".\"nickname\" IS NULL"
                .to_owned(),
            vec![Value::Null, Value::Text("old".to_owned())]
        )
    );

    let some = Elephant::new().insert_into(users.table.clone()).values((
        users.nickname.set(Some("Ana".to_owned())),
        users.nickname.set("Bia"),
    ));
    assert_eq!(
        sql(some.to_sql()).1,
        vec![Value::Text("Ana".to_owned()), Value::Text("Bia".to_owned())]
    );
}

#[test]
fn nullable_and_plain_columns_of_the_same_type_compare() {
    let users = users();
    let posts = Table::new("posts");
    let author = posts.column::<Option<i32>>("author_id");
    let query = Elephant::new()
        .select((&users.name, &author))
        .from(users.table.clone())
        .left_join(posts.clone(), author.eq(&users.id))
        .where_(users.id.eq(&author));
    assert_eq!(
        sql(query.to_sql()).0,
        "SELECT \"users\".\"name\", \"posts\".\"author_id\" FROM \"users\" \
         LEFT JOIN \"posts\" ON \"posts\".\"author_id\" = \"users\".\"id\" \
         WHERE \"users\".\"id\" = \"posts\".\"author_id\""
    );
}

#[test]
fn identifiers_are_escaped_and_values_stay_parameters() {
    let table = Table::new("odd\"table");
    let column = table.column::<String>("odd\"column");
    let hostile = "'); DROP TABLE users; --";
    let query = Elephant::new()
        .insert_into(table.clone())
        .values(column.set(hostile))
        .on_conflict_on_constraint("odd\"constraint")
        .do_update(column.set(excluded(&column)))
        .returning(&column);
    assert_eq!(
        sql(query.to_sql()),
        (
            "INSERT INTO \"odd\"\"table\" (\"odd\"\"column\") VALUES ($1) \
             ON CONFLICT ON CONSTRAINT \"odd\"\"constraint\" \
             DO UPDATE SET \"odd\"\"column\" = EXCLUDED.\"odd\"\"column\" \
             RETURNING \"odd\"\"table\".\"odd\"\"column\""
                .to_owned(),
            vec![Value::Text(hostile.to_owned())]
        )
    );
}

#[test]
fn compilation_is_deterministic() {
    let users = users();
    let build = || {
        Elephant::new()
            .update(users.table.clone())
            .set((users.name.set("x"), users.age.set(3)))
            .where_(users.id.in_([1, 2, 3]))
            .returning(&users.id)
    };
    assert_eq!(build().to_sql(), build().to_sql());
    let query = build();
    assert_eq!(query.to_sql(), query.to_sql());
}

// --- Against PostgreSQL ------------------------------------------------------
//
// Run with `scripts/test-postgres.sh start`, then
// `ELEPHANT_TEST_DATABASE_URL=... cargo test -- --ignored`.

async fn database() -> Database {
    let url = std::env::var("ELEPHANT_TEST_DATABASE_URL")
        .expect("set ELEPHANT_TEST_DATABASE_URL to run PostgreSQL tests");
    Database::connect(PoolOptions::new().max_connections(2), &url)
        .await
        .expect("connect")
}

/// A fresh `users` table named `name`, with the columns of [`users`].
async fn users_table(database: &Database, name: &str) -> Users {
    for sql in [
        format!("DROP TABLE IF EXISTS {name}"),
        format!(
            "CREATE TABLE {name} (\
             id serial PRIMARY KEY, \
             name text NOT NULL, \
             email text NOT NULL CONSTRAINT {name}_email_key UNIQUE, \
             active boolean NOT NULL DEFAULT true, \
             nickname text, \
             age integer NOT NULL DEFAULT 0, \
             created_at text NOT NULL DEFAULT 'now')"
        ),
    ] {
        Elephant::new()
            .raw(sql)
            .execute(database)
            .await
            .expect("create table");
    }
    let table = Table::new(name);
    Users {
        id: table.column("id"),
        name: table.column("name"),
        email: table.column("email"),
        active: table.column("active"),
        nickname: table.column("nickname"),
        age: table.column("age"),
        table,
    }
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn the_upsert_returns_typed_rows() {
    let database = database().await;
    let users = users_table(&database, "m05_upsert").await;
    let created_at = users.table.column::<String>("created_at");
    let upsert = |name: &str| {
        Elephant::new()
            .insert_into(users.table.clone())
            .values((
                users.name.set(name),
                users.email.set("john@example.com"),
                users.active.set(true),
            ))
            .on_conflict(&users.email)
            .do_update(users.name.set(excluded(&users.name)))
            .returning((&users.id, &created_at))
    };

    let (first_id, created): (i32, String) = upsert("John").one(&database).await.expect("insert");
    assert_eq!(created, "now");
    let (second_id, _) = upsert("Johnny").one(&database).await.expect("upsert");
    assert_eq!(first_id, second_id);

    let name = Elephant::new()
        .select(&users.name)
        .from(users.table.clone())
        .one(&database)
        .await
        .expect("read back");
    assert_eq!(name, "Johnny");
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn update_and_delete_report_affected_rows() {
    let database = database().await;
    let users = users_table(&database, "m05_counts").await;
    let inserted = Elephant::new()
        .insert_into(users.table.clone())
        .values_many(["a", "b", "c"].map(|name| {
            (
                users.name.set(name),
                users.email.set(format!("{name}@example.com")),
            )
        }))
        .execute(&database)
        .await
        .expect("insert");
    assert_eq!(inserted, 3);

    let updated = Elephant::new()
        .update(users.table.clone())
        .set(users.age.set(40))
        .where_(users.name.ne("a"))
        .execute(&database)
        .await
        .expect("update");
    assert_eq!(updated, 2);

    let removed: Vec<String> = Elephant::new()
        .delete_from(users.table.clone())
        .where_(users.age.eq(40))
        .returning(&users.name)
        .all(&database)
        .await
        .expect("delete returning");
    assert_eq!(removed.len(), 2);

    let deleted = Elephant::new()
        .delete_from(users.table.clone())
        .all_rows()
        .execute(&database)
        .await
        .expect("delete all");
    assert_eq!(deleted, 1);
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn conflicts_against_a_real_constraint() {
    let database = database().await;
    let users = users_table(&database, "m05_conflicts").await;
    let insert = |name: &str| {
        Elephant::new()
            .insert_into(users.table.clone())
            .values((users.name.set(name), users.email.set("same@example.com")))
    };
    insert("first")
        .execute(&database)
        .await
        .expect("first insert");

    let ignored = insert("second")
        .on_conflict_on_constraint("m05_conflicts_email_key")
        .do_nothing()
        .execute(&database)
        .await
        .expect("do nothing");
    assert_eq!(ignored, 0);

    let skipped = insert("third")
        .on_conflict(&users.email)
        .do_update_where(
            users.name.set(excluded(&users.name)),
            users.active.eq(false),
        )
        .returning(&users.id)
        .optional(&database)
        .await
        .expect("do update where");
    assert_eq!(skipped, None);

    let error = insert("fourth")
        .execute(&database)
        .await
        .expect_err("unique violation");
    let database_error = error.as_database_error().expect("a database error");
    assert_eq!(database_error.code(), "23505");
    assert_eq!(database_error.constraint(), Some("m05_conflicts_email_key"));
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn nulls_are_written_and_values_are_stored_literally() {
    let database = database().await;
    let users = users_table(&database, "m05_nulls").await;
    let hostile = "Robert'); DROP TABLE m05_nulls; --";

    let (id, nickname): (i32, Option<String>) = Elephant::new()
        .insert_into(users.table.clone())
        .values((
            users.name.set(hostile),
            users.email.set("r@example.com"),
            users.nickname.set("Bobby"),
        ))
        .returning((&users.id, &users.nickname))
        .one(&database)
        .await
        .expect("insert");
    assert_eq!(nickname.as_deref(), Some("Bobby"));

    let cleared: Option<String> = Elephant::new()
        .update(users.table.clone())
        .set(users.nickname.set(None))
        .where_(users.id.eq(id))
        .returning(&users.nickname)
        .one(&database)
        .await
        .expect("set null");
    assert_eq!(cleared, None);

    let (name, null_count): (String, i64) = Elephant::new()
        .raw("SELECT name, count(*) FILTER (WHERE nickname IS NULL) FROM m05_nulls GROUP BY name")
        .one_as(&database)
        .await
        .expect("read back");
    assert_eq!((name.as_str(), null_count), (hostile, 1));
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn mutations_in_a_rolled_back_transaction_leave_no_trace() {
    let database = database().await;
    let users = users_table(&database, "m05_rollback").await;
    let archive = users_table(&database, "m05_rollback_archive").await;

    let mut transaction = database.transaction().await.expect("begin");
    Elephant::new()
        .insert_into(users.table.clone())
        .values((users.name.set("Ana"), users.email.set("ana@example.com")))
        .execute(&mut transaction)
        .await
        .expect("insert");
    let copied = Elephant::new()
        .insert_into(archive.table.clone())
        .columns((&archive.name, &archive.email))
        .select(
            Elephant::new()
                .select((&users.name, &users.email))
                .from(users.table.clone()),
        )
        .execute(&mut transaction)
        .await
        .expect("insert select");
    assert_eq!(copied, 1);
    Elephant::new()
        .insert_into(Table::new("m05_rollback"))
        .default_values()
        .execute(&mut transaction)
        .await
        .expect_err("name has no default");
    transaction.rollback().await.expect("rollback");

    for table in [users.table, archive.table] {
        let rows = Elephant::new()
            .select_all()
            .from(table)
            .all(&database)
            .await
            .expect("count");
        assert!(rows.is_empty());
    }
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn update_from_and_delete_using_join_other_tables() {
    let database = database().await;
    let users = users_table(&database, "m05_joins_users").await;
    Elephant::new()
        .raw("DROP TABLE IF EXISTS m05_joins_sessions")
        .execute(&database)
        .await
        .expect("drop");
    Elephant::new()
        .raw("CREATE TABLE m05_joins_sessions (user_id integer NOT NULL, note text NOT NULL)")
        .execute(&database)
        .await
        .expect("create");
    let ids: Vec<i32> = Elephant::new()
        .insert_into(users.table.clone())
        .values_many([
            (
                users.name.set("on"),
                users.email.set("on@example.com"),
                users.active.set(true),
            ),
            (
                users.name.set("off"),
                users.email.set("off@example.com"),
                users.active.set(false),
            ),
        ])
        .returning(&users.id)
        .all(&database)
        .await
        .expect("users");
    let sessions = Table::new("m05_joins_sessions");
    let session_user = sessions.column::<i32>("user_id");
    let note = sessions.column::<String>("note");
    Elephant::new()
        .insert_into(sessions.clone())
        .values_many(
            ids.iter()
                .map(|id| (session_user.set(*id), note.set("open"))),
        )
        .execute(&database)
        .await
        .expect("sessions");

    let closed = Elephant::new()
        .update(sessions.clone())
        .set(note.set("closed"))
        .from(users.table.clone())
        .where_(session_user.eq(&users.id).and(users.active.eq(false)))
        .execute(&database)
        .await
        .expect("update from");
    assert_eq!(closed, 1);

    let removed: Vec<String> = Elephant::new()
        .delete_from(sessions.clone())
        .using(users.table.clone())
        .where_(session_user.eq(&users.id).and(users.active.eq(true)))
        .returning(&note)
        .all(&database)
        .await
        .expect("delete using");
    assert_eq!(removed, vec!["open".to_owned()]);

    let remaining: Vec<String> = Elephant::new()
        .select(&note)
        .from(sessions)
        .all(&database)
        .await
        .expect("remaining");
    assert_eq!(remaining, vec!["closed".to_owned()]);
}
