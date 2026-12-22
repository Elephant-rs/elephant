//! The advanced PostgreSQL query features of Milestone 08 against a real
//! server: expressions, composition, windows, JSONB and locking.
//!
//! Ignored by default; see `scripts/test-postgres.sh`.

// The row types are the tuples the queries project.
#![allow(clippy::type_complexity)]

use std::collections::BTreeSet;

use chrono::{DateTime, Utc};
use elephant::{
    Column, Connection, Cte, Database, Elephant, PoolOptions, Table, Window, case_when, coalesce,
    count_all, exists, greatest, jsonb_agg, jsonb_build_object, lag, length, lower, row_number,
    string_agg, sum, upper,
};
use uuid::Uuid;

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

struct Categories {
    table: Table,
    id: Column<Uuid>,
    parent: Column<Option<Uuid>>,
    name: Column<String>,
    created_at: Column<DateTime<Utc>>,
}

fn categories() -> Categories {
    let table = Table::new("m08_categories");
    Categories {
        id: table.column("id"),
        parent: table.column("parent_id"),
        name: table.column("name"),
        created_at: table.column("created_at"),
        table,
    }
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn recursive_cte_with_window_function_returns_typed_rows() {
    let mut connection = connect().await;
    run(
        &mut connection,
        "CREATE TEMPORARY TABLE m08_categories (id uuid PRIMARY KEY, parent_id uuid, \
         name text NOT NULL, created_at timestamptz NOT NULL)",
    )
    .await;
    let c = categories();
    let db = Elephant::new();
    let root = Uuid::from_u128(1);
    let rows = [
        (root, None, "root"),
        (Uuid::from_u128(2), Some(root), "a"),
        (Uuid::from_u128(3), Some(root), "b"),
        (Uuid::from_u128(4), Some(Uuid::from_u128(2)), "a1"),
        (Uuid::from_u128(5), None, "other"),
    ];
    let base = DateTime::<Utc>::from_timestamp(1_700_000_000, 0).unwrap();
    for (index, (id, parent, name)) in rows.into_iter().enumerate() {
        db.insert_into(c.table.clone())
            .values((
                c.id.set(id),
                c.parent.set(parent),
                c.name.set(name),
                c.created_at
                    .set(base + chrono::Duration::seconds(index as i64)),
            ))
            .execute(&mut connection)
            .await
            .unwrap();
    }

    let tree = Cte::recursive(
        "tree",
        db.select((&c.id, &c.name, &c.created_at))
            .from(c.table.clone())
            .where_(c.id.eq(root)),
        |tree| {
            let (tree_id, _, _) = tree.columns();
            db.select((&c.id, &c.name, &c.created_at))
                .from(c.table.clone())
                .inner_join(tree, c.parent.eq(&tree_id))
        },
    );
    let (id, name, created_at) = tree.columns();
    let found: Vec<(Uuid, String, DateTime<Utc>, i64)> = db
        .select((
            &id,
            &name,
            &created_at,
            row_number().over(Window::new().order_by(created_at.desc())),
        ))
        .with(&tree)
        .from(&tree)
        .order_by(created_at.asc())
        .all(&mut connection)
        .await
        .unwrap();
    assert_eq!(
        found,
        vec![
            (root, "root".to_owned(), base, 4),
            (
                Uuid::from_u128(2),
                "a".to_owned(),
                base + chrono::Duration::seconds(1),
                3
            ),
            (
                Uuid::from_u128(3),
                "b".to_owned(),
                base + chrono::Duration::seconds(2),
                2
            ),
            (
                Uuid::from_u128(4),
                "a1".to_owned(),
                base + chrono::Duration::seconds(3),
                1
            ),
        ]
    );
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn expressions_evaluate_as_postgresql_does() {
    let mut connection = connect().await;
    run(
        &mut connection,
        "CREATE TEMPORARY TABLE m08_people (id integer, name text, nickname text, age integer)",
    )
    .await;
    run(
        &mut connection,
        "INSERT INTO m08_people VALUES (1, 'Ana', NULL, 10), (2, 'Bo', ' bob ', 15), \
         (3, 'Cy', 'cy', 40)",
    )
    .await;
    let people = Table::new("m08_people");
    let id: Column<i32> = people.column("id");
    let name: Column<String> = people.column("name");
    let nickname: Column<Option<String>> = people.column("nickname");
    let age: Column<i32> = people.column("age");
    let db = Elephant::new();

    let rows: Vec<(String, String, i32, i32, Option<i32>, String, i64)> = db
        .select((
            case_when::<String, _>(age.lt(13), "child")
                .when(age.lt(18), "teen")
                .otherwise("adult"),
            upper(coalesce(&nickname, &name)).concat("!"),
            age.add(1).mul(2).rem(7),
            greatest(&age, 12),
            length(elephant::trim(&nickname)),
            lower(&name),
            age.cast::<i64>(),
        ))
        .from(people.clone())
        .where_(
            (!age.between(11, 14))
                .and(id.eq_any(vec![1, 2, 3, 4]))
                .and(id.ne_all(Vec::<i32>::new()))
                .and(nickname.is_distinct_from("nobody")),
        )
        .order_by(id.asc())
        .all(&mut connection)
        .await
        .unwrap();
    assert_eq!(
        rows,
        vec![
            (
                "child".to_owned(),
                "ANA!".to_owned(),
                1,
                12,
                None,
                "ana".to_owned(),
                10
            ),
            (
                "teen".to_owned(),
                " BOB !".to_owned(),
                4,
                15,
                Some(3),
                "bo".to_owned(),
                15
            ),
            (
                "adult".to_owned(),
                "CY!".to_owned(),
                5,
                40,
                Some(2),
                "cy".to_owned(),
                40
            ),
        ]
    );

    let older: Vec<(i32, Option<i32>)> = db
        .select((&id, {
            let other_age = people.alias("p").column::<i32>("age");
            db.select(elephant::max(&other_age))
                .from(people.alias("p"))
                .where_(other_age.lt(&age))
                .scalar()
        }))
        .from(people.clone())
        .where_(exists(db.select(&id).from(people.alias("q"))))
        .order_by(id.asc())
        .all(&mut connection)
        .await
        .unwrap();
    assert_eq!(older, vec![(1, None), (2, Some(10)), (3, Some(15))]);
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn set_operations_derived_tables_and_lateral_joins() {
    let mut connection = connect().await;
    run(
        &mut connection,
        "CREATE TEMPORARY TABLE m08_a (id integer, name text)",
    )
    .await;
    run(
        &mut connection,
        "CREATE TEMPORARY TABLE m08_b (id integer, score integer)",
    )
    .await;
    run(
        &mut connection,
        "INSERT INTO m08_a VALUES (1, 'x'), (2, 'y'), (3, 'z')",
    )
    .await;
    run(
        &mut connection,
        "INSERT INTO m08_b VALUES (1, 5), (1, 9), (1, 7), (2, 3), (4, 1)",
    )
    .await;
    let a = Table::new("m08_a");
    let b = Table::new("m08_b");
    let a_id: Column<i32> = a.column("id");
    let a_name: Column<String> = a.column("name");
    let b_id: Column<i32> = b.column("id");
    let score: Column<i32> = b.column("score");
    let db = Elephant::new();

    let union: Vec<i32> = db
        .select(&a_id)
        .from(a.clone())
        .union(db.select(&b_id).from(b.clone()))
        .order_by(a_id.desc())
        .all(&mut connection)
        .await
        .unwrap();
    assert_eq!(union, vec![4, 3, 2, 1]);
    let union_all = db
        .select(&a_id)
        .from(a.clone())
        .union_all(db.select(&b_id).from(b.clone()))
        .all(&mut connection)
        .await
        .unwrap();
    assert_eq!(union_all.len(), 8);
    let intersect: Vec<i32> = db
        .select(&a_id)
        .from(a.clone())
        .intersect(db.select(&b_id).from(b.clone()))
        .order_by(a_id.asc())
        .all(&mut connection)
        .await
        .unwrap();
    assert_eq!(intersect, vec![1, 2]);
    let except: Vec<i32> = db
        .select(&a_id)
        .from(a.clone())
        .except(db.select(&b_id).from(b.clone()))
        .all(&mut connection)
        .await
        .unwrap();
    assert_eq!(except, vec![3]);

    let top = db
        .select(&score)
        .from(b.clone())
        .where_(b_id.eq(&a_id))
        .order_by(score.desc())
        .limit(2)
        .alias("top")
        .lateral();
    let top_score = top.column();
    let best: Vec<(String, i32)> = db
        .select((&a_name, &top_score))
        .from(a.clone())
        .cross_join(top)
        .order_by((a_name.asc(), top_score.desc()))
        .all(&mut connection)
        .await
        .unwrap();
    assert_eq!(
        best,
        vec![
            ("x".to_owned(), 9),
            ("x".to_owned(), 7),
            ("y".to_owned(), 3)
        ]
    );

    let totals = db
        .select((&b_id, sum(&score).alias("total")))
        .from(b.clone())
        .group_by(&b_id)
        .alias("totals");
    let (_, total) = totals.columns();
    let joined: Vec<(String, Option<i64>)> = db
        .select((&a_name, &total))
        .from(a.clone())
        .left_join_using(totals, ["id"])
        .order_by(a_name.asc())
        .all_as(&mut connection)
        .await
        .unwrap();
    assert_eq!(
        joined,
        vec![
            ("x".to_owned(), Some(21)),
            ("y".to_owned(), Some(3)),
            ("z".to_owned(), None)
        ]
    );
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn mutation_ctes_return_rows_to_the_outer_query() {
    let mut connection = connect().await;
    run(
        &mut connection,
        "CREATE TEMPORARY TABLE m08_jobs (id integer, state text)",
    )
    .await;
    run(
        &mut connection,
        "INSERT INTO m08_jobs VALUES (1, 'done'), (2, 'done'), (3, 'new')",
    )
    .await;
    let jobs = Table::new("m08_jobs");
    let id: Column<i32> = jobs.column("id");
    let state: Column<String> = jobs.column("state");
    let db = Elephant::new();
    let removed = Cte::new(
        "removed",
        db.delete_from(jobs.clone())
            .where_(state.eq("done"))
            .returning((&id, &state)),
    );
    let (removed_id, _) = removed.columns();
    let total: (i64, Option<i64>) = db
        .select((count_all(), sum(&removed_id)))
        .with(&removed)
        .from(&removed)
        .one_as(&mut connection)
        .await
        .unwrap();
    assert_eq!(total, (2, Some(3)));
    let left: Vec<i32> = db
        .select(&id)
        .from(jobs)
        .all(&mut connection)
        .await
        .unwrap();
    assert_eq!(left, vec![3]);
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn window_functions_and_filtered_aggregates() {
    let mut connection = connect().await;
    run(
        &mut connection,
        "CREATE TEMPORARY TABLE m08_scores (team text, player text, points integer)",
    )
    .await;
    run(
        &mut connection,
        "INSERT INTO m08_scores VALUES ('a', 'p1', 10), ('a', 'p2', 30), ('a', 'p3', NULL), \
         ('b', 'p4', 5)",
    )
    .await;
    let scores = Table::new("m08_scores");
    let team: Column<String> = scores.column("team");
    let player: Column<String> = scores.column("player");
    let points: Column<Option<i32>> = scores.column("points");
    let db = Elephant::new();

    let ranked: Vec<(String, i64, Option<i32>)> = db
        .select((
            &player,
            elephant::rank().over(
                Window::new()
                    .partition_by(&team)
                    .order_by(points.desc().nulls_last()),
            ),
            lag(&points).over(Window::new().partition_by(&team).order_by(player.asc())),
        ))
        .from(scores.clone())
        .order_by(player.asc())
        .all(&mut connection)
        .await
        .unwrap();
    assert_eq!(
        ranked,
        vec![
            ("p1".to_owned(), 2, None),
            ("p2".to_owned(), 1, Some(10)),
            ("p3".to_owned(), 3, Some(30)),
            ("p4".to_owned(), 1, None),
        ]
    );

    let summary: Vec<(String, i64, i64, String, Vec<Option<i32>>)> = db
        .select((
            &team,
            count_all(),
            count_all().filter(points.is_null()),
            string_agg(&player, ","),
            elephant::array_agg(&points),
        ))
        .from(scores.clone())
        .group_by(&team)
        .having(elephant::bool_or(points.gt(1)))
        .order_by(team.asc())
        .all(&mut connection)
        .await
        .unwrap();
    assert_eq!(summary.len(), 2);
    assert_eq!(summary[0].1, 3);
    assert_eq!(summary[0].2, 1);
    assert_eq!(
        summary[0].3.split(',').collect::<BTreeSet<_>>(),
        BTreeSet::from(["p1", "p2", "p3"])
    );
    assert_eq!(summary[0].4.len(), 3);
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn jsonb_operators_take_parameters_next_to_question_marks() {
    let mut connection = connect().await;
    run(
        &mut connection,
        "CREATE TEMPORARY TABLE m08_events (id integer, payload jsonb)",
    )
    .await;
    run(
        &mut connection,
        "INSERT INTO m08_events VALUES \
         (1, '{\"kind\": \"click\", \"user\": {\"name\": \"ana\"}, \"tags\": [\"a\", \"b\"]}'), \
         (2, '{\"kind\": \"view\", \"user\": {\"name\": \"bo\"}}'), \
         (3, '[\"kind\", 7]')",
    )
    .await;
    let events = Table::new("m08_events");
    let id: Column<i32> = events.column("id");
    let payload: Column<serde_json::Value> = events.column("payload");
    let db = Elephant::new();

    let has_key = |key: &str| {
        db.select(&id)
            .from(events.clone())
            .where_(payload.has_key(key).and(id.gt(0)))
            .order_by(id.asc())
    };
    assert_eq!(
        has_key("kind").all(&mut connection).await.unwrap(),
        vec![1, 2, 3]
    );
    assert_eq!(has_key("tags").all(&mut connection).await.unwrap(), vec![1]);

    let names: Vec<(
        i32,
        Option<String>,
        Option<String>,
        Option<serde_json::Value>,
    )> = db
        .select((
            &id,
            payload.get("user").get_text("name"),
            payload.path_text(["tags", "1"]),
            payload.get(1),
        ))
        .from(events.clone())
        .where_(
            payload
                .has_any_key(["user", "nothing"])
                .or(payload.contains(serde_json::json!([7]))),
        )
        .order_by(id.asc())
        .all(&mut connection)
        .await
        .unwrap();
    assert_eq!(
        names,
        vec![
            (1, Some("ana".to_owned()), Some("b".to_owned()), None),
            (2, Some("bo".to_owned()), None, None),
            (3, None, None, Some(serde_json::json!(7))),
        ]
    );

    let clicks: Vec<i32> = db
        .select(&id)
        .from(events.clone())
        .where_(
            payload
                .contains(serde_json::json!({"kind": "click"}))
                .and(payload.has_all_keys(["kind", "user"]))
                .and(payload.path(["user", "name"]).eq(serde_json::json!("ana"))),
        )
        .all(&mut connection)
        .await
        .unwrap();
    assert_eq!(clicks, vec![1]);

    let built: serde_json::Value = db
        .select(jsonb_agg(
            jsonb_build_object()
                .entry("id", &id)
                .entry("kind", payload.get_text("kind"))
                .build(),
        ))
        .from(events.clone())
        .where_(id.lt(3))
        .one(&mut connection)
        .await
        .unwrap();
    assert_eq!(
        built,
        serde_json::json!([{"id": 1, "kind": "click"}, {"id": 2, "kind": "view"}])
    );
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn skip_locked_lets_two_workers_share_a_queue_without_duplicates() {
    let database = Database::connect(PoolOptions::new().max_connections(3), &database_url())
        .await
        .unwrap();
    let mut setup = database.acquire().await.unwrap();
    setup
        .execute(
            &Elephant::new()
                .raw("DROP TABLE IF EXISTS m08_queue")
                .to_sql(),
        )
        .await
        .unwrap();
    setup
        .execute(
            &Elephant::new()
                .raw("CREATE TABLE m08_queue AS SELECT generate_series(1, 20) AS id, false AS done")
                .to_sql(),
        )
        .await
        .unwrap();
    drop(setup);

    let worker = |database: Database| async move {
        let queue = Table::new("m08_queue");
        let id: Column<i32> = queue.column("id");
        let done: Column<bool> = queue.column("done");
        let db = Elephant::new();
        let mut claimed = Vec::new();
        loop {
            let mut transaction = database.transaction().await.unwrap();
            let next: Option<i32> = db
                .select(&id)
                .from(queue.clone())
                .where_(done.eq(false))
                .order_by(id.asc())
                .limit(1)
                .for_update()
                .skip_locked()
                .optional(&mut transaction)
                .await
                .unwrap();
            let Some(next) = next else {
                break;
            };
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            db.update(queue.clone())
                .set(done.set(true))
                .where_(id.eq(next))
                .execute(&mut transaction)
                .await
                .unwrap();
            transaction.commit().await.unwrap();
            claimed.push(next);
        }
        claimed
    };
    let (first, second) = tokio::join!(worker(database.clone()), worker(database.clone()));
    assert!(
        !first.is_empty() && !second.is_empty(),
        "both workers took jobs"
    );
    let mut all: Vec<i32> = first.iter().chain(&second).copied().collect();
    all.sort_unstable();
    assert_eq!(all, (1..=20).collect::<Vec<_>>(), "every job exactly once");

    let mut cleanup = database.acquire().await.unwrap();
    cleanup
        .execute(&Elephant::new().raw("DROP TABLE m08_queue").to_sql())
        .await
        .unwrap();
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn nowait_fails_on_a_locked_row() {
    let database = Database::connect(PoolOptions::new().max_connections(2), &database_url())
        .await
        .unwrap();
    let db = Elephant::new();
    let mut setup = database.acquire().await.unwrap();
    setup
        .execute(
            &db.raw("CREATE TABLE IF NOT EXISTS m08_locked (id integer)")
                .to_sql(),
        )
        .await
        .unwrap();
    setup
        .execute(&db.raw("TRUNCATE m08_locked").to_sql())
        .await
        .unwrap();
    setup
        .execute(&db.raw("INSERT INTO m08_locked VALUES (1)").to_sql())
        .await
        .unwrap();
    drop(setup);
    let mut first = database.transaction().await.unwrap();
    let locked = Table::new("m08_locked");
    let id: Column<i32> = locked.column("id");
    let held: Vec<i32> = db
        .select(&id)
        .from(locked.clone())
        .for_update()
        .all(&mut first)
        .await
        .unwrap();
    assert_eq!(held.len(), 1);
    let mut second = database.transaction().await.unwrap();
    let error = db
        .select(&id)
        .from(locked.clone())
        .for_update()
        .nowait()
        .all(&mut second)
        .await
        .unwrap_err();
    assert!(error.to_string().contains("55P03") || format!("{error:?}").contains("55P03"));
    drop(second);
    first.rollback().await.unwrap();
    let mut cleanup = database.acquire().await.unwrap();
    cleanup
        .execute(&db.raw("DROP TABLE m08_locked").to_sql())
        .await
        .unwrap();
}
