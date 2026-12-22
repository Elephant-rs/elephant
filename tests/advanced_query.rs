//! SQL and bindings of the advanced PostgreSQL query features (Milestone
//! 08), compiled offline.

use elephant::{
    CompileError, Cte, Elephant, Expression, Table, Value, Window, array_agg, avg, bool_and,
    case_when, coalesce, count, count_all, dense_rank, exists, greatest, lag, lead, least, length,
    lower, max, nullif, rank, row_number, string_agg, sum, trim, upper,
};

struct Schema {
    users: Table,
    id: elephant::Column<i32>,
    name: elephant::Column<String>,
    nickname: elephant::Column<Option<String>>,
    age: elephant::Column<i32>,
    manager: elephant::Column<Option<i32>>,
    posts: Table,
    post_id: elephant::Column<i32>,
    author: elephant::Column<i32>,
    score: elephant::Column<f64>,
}

fn schema() -> Schema {
    let users = Table::new("users");
    let posts = Table::new("posts");
    Schema {
        id: users.column("id"),
        name: users.column("name"),
        nickname: users.column("nickname"),
        age: users.column("age"),
        manager: users.column("manager_id"),
        post_id: posts.column("id"),
        author: posts.column("author_id"),
        score: posts.column("score"),
        users,
        posts,
    }
}

fn sql<O>(query: &elephant::SelectQuery<O>) -> (String, Vec<Value>) {
    let compiled = query.to_sql().expect("the query compiles");
    (compiled.sql, compiled.parameters)
}

#[test]
fn conditional_expressions() {
    let s = schema();
    let db = Elephant::new();
    let label = case_when::<String, _>(s.age.lt(13), "child")
        .when(s.age.lt(18), "teen")
        .otherwise("adult");
    let query = db
        .select((
            label,
            coalesce(&s.nickname, &s.name),
            nullif(&s.age, 0),
            greatest(&s.age, 18),
            least(&s.age, &s.id),
            case_when::<i32, _>(s.age.gt(1), 1).end(),
        ))
        .from(s.users.clone());
    assert_eq!(
        sql(&query),
        (
            "SELECT CASE WHEN \"users\".\"age\" < $1 THEN $2 WHEN \"users\".\"age\" < $3 THEN $4 \
             ELSE $5 END, COALESCE(\"users\".\"nickname\", \"users\".\"name\"), \
             NULLIF(\"users\".\"age\", $6), GREATEST(\"users\".\"age\", $7), \
             LEAST(\"users\".\"age\", \"users\".\"id\"), \
             CASE WHEN \"users\".\"age\" > $8 THEN $9 END FROM \"users\""
                .to_owned(),
            vec![
                Value::Int4(13),
                Value::Text("child".to_owned()),
                Value::Int4(18),
                Value::Text("teen".to_owned()),
                Value::Text("adult".to_owned()),
                Value::Int4(0),
                Value::Int4(18),
                Value::Int4(1),
                Value::Int4(1),
            ]
        )
    );
}

#[test]
fn predicates() {
    let s = schema();
    let db = Elephant::new();
    let has_posts = exists(
        db.select(&s.post_id)
            .from(s.posts.clone())
            .where_(s.author.eq(&s.id)),
    );
    let query = db.select(&s.id).from(s.users.clone()).where_(
        (!s.age.between(18, 65))
            .or(s.manager.is_distinct_from(7))
            .and(s.manager.is_not_distinct_from(&s.id))
            .and(has_posts)
            .and(s.id.eq_any(vec![1, 2, 3]))
            .and(s.id.ne_all(vec![9])),
    );
    let (text, parameters) = sql(&query);
    assert_eq!(
        text,
        "SELECT \"users\".\"id\" FROM \"users\" WHERE \
         (NOT \"users\".\"age\" BETWEEN $1 AND $2 OR \"users\".\"manager_id\" IS DISTINCT FROM $3) \
         AND \"users\".\"manager_id\" IS NOT DISTINCT FROM \"users\".\"id\" \
         AND EXISTS (SELECT \"posts\".\"id\" FROM \"posts\" WHERE \"posts\".\"author_id\" = \"users\".\"id\") \
         AND \"users\".\"id\" = ANY ($4) AND \"users\".\"id\" <> ALL ($5)"
    );
    assert_eq!(parameters.len(), 5);
    assert!(matches!(&parameters[3], Value::Array(array) if array.elements().len() == 3));
}

#[test]
fn not_binds_looser_than_comparison_and_tighter_than_and() {
    let s = schema();
    let query = Elephant::new()
        .select(&s.id)
        .from(s.users.clone())
        .where_(!(s.age.gt(1).and(s.age.lt(5))));
    assert_eq!(
        sql(&query).0,
        "SELECT \"users\".\"id\" FROM \"users\" WHERE NOT (\"users\".\"age\" > $1 AND \"users\".\"age\" < $2)"
    );
}

#[test]
fn arithmetic_text_functions_and_casts() {
    let s = schema();
    let query = Elephant::new()
        .select((
            s.age.add(1).mul(&s.id),
            s.age.sub(&s.id).div(2).rem(3),
            upper(&s.name).concat(" ").concat(lower(&s.name)),
            length(trim(&s.nickname)),
            s.age.cast::<i64>(),
            s.score.cast::<String>(),
        ))
        .from(s.users.clone());
    assert_eq!(
        sql(&query).0,
        "SELECT (\"users\".\"age\" + $1) * \"users\".\"id\", \
         ((\"users\".\"age\" - \"users\".\"id\") / $2) % $3, \
         (upper(\"users\".\"name\") || $4) || lower(\"users\".\"name\"), \
         length(trim(\"users\".\"nickname\")), CAST(\"users\".\"age\" AS bigint), \
         CAST(\"posts\".\"score\" AS text) FROM \"users\""
    );
}

#[test]
fn scalar_subqueries_are_nullable_values() {
    let s = schema();
    let db = Elephant::new();
    let latest: Expression<Option<i32>> = db
        .select(max(&s.post_id))
        .from(s.posts.clone())
        .where_(s.author.eq(&s.id))
        .scalar();
    let query = db.select((&s.id, latest)).from(s.users.clone());
    assert_eq!(
        sql(&query).0,
        "SELECT \"users\".\"id\", (SELECT MAX(\"posts\".\"id\") FROM \"posts\" \
         WHERE \"posts\".\"author_id\" = \"users\".\"id\") FROM \"users\""
    );
}

#[test]
fn parameters_are_numbered_across_ctes_subqueries_and_lateral() {
    let s = schema();
    let db = Elephant::new();
    let adults = Cte::new(
        "adults",
        db.select((&s.id, &s.name))
            .from(s.users.clone())
            .where_(s.age.gte(18)),
    );
    let (adult_id, adult_name) = adults.columns();
    let top_posts = db
        .select((&s.post_id, &s.score))
        .from(s.posts.clone())
        .where_(s.author.eq(&adult_id).and(s.score.gt(100.0)))
        .order_by(s.score.desc())
        .limit(3)
        .alias("top")
        .lateral();
    let (top_id, top_score) = top_posts.columns();
    let query = db
        .select((&adult_name, &top_id, &top_score))
        .with(&adults)
        .from(&adults)
        .cross_join(top_posts)
        .where_(
            adult_name.ne("root").and(
                top_id.in_subquery(
                    db.select(&s.post_id)
                        .from(s.posts.clone())
                        .where_(s.score.lt(1000.0)),
                ),
            ),
        );
    assert_eq!(
        sql(&query),
        (
            "WITH \"adults\" (\"id\", \"name\") AS (SELECT \"users\".\"id\", \"users\".\"name\" \
             FROM \"users\" WHERE \"users\".\"age\" >= $1) \
             SELECT \"adults\".\"name\", \"top\".\"id\", \"top\".\"score\" FROM \"adults\" \
             CROSS JOIN LATERAL (SELECT \"posts\".\"id\", \"posts\".\"score\" FROM \"posts\" \
             WHERE \"posts\".\"author_id\" = \"adults\".\"id\" AND \"posts\".\"score\" > $2 \
             ORDER BY \"posts\".\"score\" DESC LIMIT 3) AS \"top\" (\"id\", \"score\") \
             WHERE \"adults\".\"name\" <> $3 AND \"top\".\"id\" IN (SELECT \"posts\".\"id\" \
             FROM \"posts\" WHERE \"posts\".\"score\" < $4)"
                .to_owned(),
            vec![
                Value::Int4(18),
                Value::Float8(100.0),
                Value::Text("root".to_owned()),
                Value::Float8(1000.0),
            ]
        )
    );
}

#[test]
fn recursive_ctes_walk_a_hierarchy() {
    let s = schema();
    let db = Elephant::new();
    let chain = Cte::recursive(
        "chain",
        db.select((&s.id, &s.manager))
            .from(s.users.clone())
            .where_(s.id.eq(5)),
        |chain| {
            let (_, chain_manager) = chain.columns();
            db.select((&s.id, &s.manager))
                .from(s.users.clone())
                .inner_join(chain, s.id.eq(&chain_manager))
        },
    );
    let query = db.select(chain.columns().0).with(&chain).from(&chain);
    assert_eq!(
        sql(&query).0,
        "WITH RECURSIVE \"chain\" (\"id\", \"manager_id\") AS (SELECT \"users\".\"id\", \
         \"users\".\"manager_id\" FROM \"users\" WHERE \"users\".\"id\" = $1 UNION ALL \
         SELECT \"users\".\"id\", \"users\".\"manager_id\" FROM \"users\" INNER JOIN \"chain\" \
         ON \"users\".\"id\" = \"chain\".\"manager_id\") SELECT \"chain\".\"id\" FROM \"chain\""
    );
}

#[test]
fn mutation_ctes_name_their_returning_columns() {
    let s = schema();
    let db = Elephant::new();
    let removed = Cte::new(
        "removed",
        db.delete_from(s.posts.clone())
            .where_(s.score.lt(0.0))
            .returning((&s.post_id, &s.author)),
    );
    let (_, removed_author) = removed.columns();
    let query = db
        .select((&removed_author, count_all()))
        .with(&removed)
        .from(&removed)
        .group_by(&removed_author);
    assert_eq!(
        sql(&query).0,
        "WITH \"removed\" (\"id\", \"author_id\") AS (DELETE FROM \"posts\" WHERE \
         \"posts\".\"score\" < $1 RETURNING \"posts\".\"id\", \"posts\".\"author_id\") \
         SELECT \"removed\".\"author_id\", COUNT(*) FROM \"removed\" GROUP BY \"removed\".\"author_id\""
    );
}

#[test]
fn set_operations_parenthesize_their_right_operand() {
    let s = schema();
    let db = Elephant::new();
    let query = db
        .select(&s.id)
        .from(s.users.clone())
        .where_(s.age.gt(30))
        .union(db.select(&s.author).from(s.posts.clone()).limit(5))
        .except(db.select(&s.id).from(s.users.clone()).where_(s.age.eq(40)))
        .order_by(s.id.asc())
        .limit(10);
    assert_eq!(
        sql(&query),
        (
            "SELECT \"users\".\"id\" FROM \"users\" WHERE \"users\".\"age\" > $1 UNION \
             (SELECT \"posts\".\"author_id\" FROM \"posts\" LIMIT 5) EXCEPT \
             (SELECT \"users\".\"id\" FROM \"users\" WHERE \"users\".\"age\" = $2) \
             ORDER BY 1 ASC LIMIT 10"
                .to_owned(),
            vec![Value::Int4(30), Value::Int4(40)]
        )
    );
    let other = db.select(&s.id).from(s.users.clone());
    assert!(
        sql(&other.clone().union_all(other.clone()))
            .0
            .contains(" UNION ALL (")
    );
    assert!(
        sql(&other.clone().intersect(other.clone()))
            .0
            .contains(" INTERSECT (")
    );
}

#[test]
fn join_using_and_derived_tables() {
    let s = schema();
    let db = Elephant::new();
    let totals = db
        .select((&s.author, sum(&s.score).alias("total")))
        .from(s.posts.clone())
        .group_by(&s.author)
        .alias("totals");
    let (total_author, _total) = totals.columns();
    let query = db
        .select(&s.name)
        .from(s.users.clone())
        .left_join(totals, total_author.eq(&s.id))
        .inner_join_using(Table::new("profiles"), ["id"]);
    assert_eq!(
        sql(&query).0,
        "SELECT \"users\".\"name\" FROM \"users\" LEFT JOIN (SELECT \"posts\".\"author_id\", \
         SUM(\"posts\".\"score\") AS \"total\" FROM \"posts\" GROUP BY \"posts\".\"author_id\") \
         AS \"totals\" (\"author_id\", \"total\") ON \"totals\".\"author_id\" = \"users\".\"id\" \
         INNER JOIN \"profiles\" USING (\"id\")"
    );
}

#[test]
fn unaliased_expressions_get_positional_names() {
    let s = schema();
    let db = Elephant::new();
    let counts = db
        .select(count(&s.post_id))
        .from(s.posts.clone())
        .alias("c");
    assert_eq!(counts.column().name().as_str(), "column1");
}

#[test]
fn window_functions_and_aggregates() {
    let s = schema();
    let db = Elephant::new();
    let by_author = Window::new()
        .partition_by(&s.author)
        .order_by(s.score.desc().nulls_last());
    let query = db
        .select((
            row_number().over(by_author.clone()),
            rank().over(by_author.clone()),
            dense_rank().over(Window::new().order_by(s.score.asc().nulls_first())),
            lag(&s.score).over(by_author.clone()),
            lead(&s.score).over(by_author.clone()),
            sum(&s.score).over(Window::new().partition_by(&s.author)),
            avg(&s.score).filter(s.score.gt(0.0)).over(Window::new()),
        ))
        .from(s.posts.clone());
    assert_eq!(
        sql(&query).0,
        "SELECT row_number() OVER (PARTITION BY \"posts\".\"author_id\" ORDER BY \
         \"posts\".\"score\" DESC NULLS LAST), rank() OVER (PARTITION BY \"posts\".\"author_id\" \
         ORDER BY \"posts\".\"score\" DESC NULLS LAST), dense_rank() OVER (ORDER BY \
         \"posts\".\"score\" ASC NULLS FIRST), lag(\"posts\".\"score\") OVER (PARTITION BY \
         \"posts\".\"author_id\" ORDER BY \"posts\".\"score\" DESC NULLS LAST), \
         lead(\"posts\".\"score\") OVER (PARTITION BY \"posts\".\"author_id\" ORDER BY \
         \"posts\".\"score\" DESC NULLS LAST), SUM(\"posts\".\"score\") OVER (PARTITION BY \
         \"posts\".\"author_id\"), AVG(\"posts\".\"score\") FILTER (WHERE \"posts\".\"score\" > $1) \
         OVER () FROM \"posts\""
    );

    let query = db
        .select((
            &s.author,
            count_all(),
            count_all().filter(s.score.lt(0.0)),
            string_agg(&s.name, ", "),
            array_agg(&s.score),
            bool_and(s.score.gt(0.0)),
        ))
        .from(s.posts.clone())
        .group_by(&s.author)
        .having(count_all().gt(1_i64).and(bool_and(s.score.gt(0.0)).into()));
    let _aggregate_predicate = db
        .select(&s.author)
        .from(s.posts.clone())
        .group_by(&s.author)
        .having(bool_and(s.score.gt(0.0)));
    assert_eq!(
        sql(&query).0,
        "SELECT \"posts\".\"author_id\", COUNT(*), COUNT(*) FILTER (WHERE \"posts\".\"score\" < $1), \
         string_agg(\"users\".\"name\", $2), array_agg(\"posts\".\"score\"), \
         bool_and(\"posts\".\"score\" > $3) FROM \"posts\" GROUP BY \"posts\".\"author_id\" \
         HAVING COUNT(*) > $4 AND bool_and(\"posts\".\"score\" > $5)"
    );
}

#[test]
fn locking_clauses() {
    let s = schema();
    let db = Elephant::new();
    let base = || db.select(&s.id).from(s.users.clone());
    let cases = [
        (base().for_update(), " FOR UPDATE"),
        (
            base().for_no_key_update().nowait(),
            " FOR NO KEY UPDATE NOWAIT",
        ),
        (base().for_share().of(&s.users), " FOR SHARE OF \"users\""),
        (
            base().for_key_share().skip_locked(),
            " FOR KEY SHARE SKIP LOCKED",
        ),
        (
            base()
                .for_update()
                .of(&s.users)
                .skip_locked()
                .for_share()
                .of(&s.posts),
            " FOR UPDATE OF \"users\" SKIP LOCKED FOR SHARE OF \"posts\"",
        ),
    ];
    for (query, suffix) in cases {
        let text = sql(&query).0;
        assert_eq!(
            text,
            format!("SELECT \"users\".\"id\" FROM \"users\"{suffix}")
        );
    }
    let aliased = s.users.alias("u");
    let text = sql(&db
        .select(aliased.column::<i32>("id"))
        .from(aliased.clone())
        .for_update()
        .of(&aliased))
    .0;
    assert!(text.ends_with("FOR UPDATE OF \"u\""), "{text}");
}

#[test]
fn invalid_locking_combinations_are_compile_errors() {
    let s = schema();
    let db = Elephant::new();
    let base = || db.select(&s.id).from(s.users.clone());
    assert_eq!(
        base()
            .for_update()
            .nowait()
            .skip_locked()
            .to_sql()
            .unwrap_err(),
        CompileError::ConflictingLockWait
    );
    assert_eq!(
        base().skip_locked().to_sql().unwrap_err(),
        CompileError::LockModifierWithoutLock
    );
    assert_eq!(
        base().union(base()).for_update().to_sql().unwrap_err(),
        CompileError::LockingWithSetOperation
    );
    assert_eq!(
        base()
            .union(base())
            .order_by(s.age.asc())
            .to_sql()
            .unwrap_err(),
        CompileError::SetOperationOrderNotProjected
    );
}

#[cfg(feature = "serde_json")]
#[test]
fn jsonb_operators_bind_keys_and_paths() {
    use elephant::{Json, jsonb_agg, jsonb_build_object};

    let events = Table::new("events");
    let payload = events.column::<serde_json::Value>("payload");
    let tags = events.column::<Option<Json<Vec<String>>>>("tags");
    let query = Elephant::new()
        .select((
            payload.get("user").get_text("name"),
            payload.get(0),
            payload.path(["a", "b"]),
            payload.path_text(["a", "0"]),
            jsonb_build_object().entry("p", &payload).build(),
            jsonb_agg(&payload),
        ))
        .from(events.clone())
        .where_(
            payload
                .has_key("user")
                .and(payload.has_any_key(["x", "y"]))
                .and(payload.has_all_keys(["a"]))
                .and(payload.contains(serde_json::json!({"kind": "click"})))
                .and(tags.contained_by(Json(vec!["a".to_owned()])))
                .and(payload.get_text("id").eq("7")),
        )
        .group_by(&payload);
    let (text, parameters) = sql(&query);
    assert_eq!(
        text,
        "SELECT (\"events\".\"payload\" -> $1) ->> $2, \"events\".\"payload\" -> $3, \
         \"events\".\"payload\" #> $4, \"events\".\"payload\" #>> $5, \
         jsonb_build_object(CAST($6 AS text), \"events\".\"payload\"), jsonb_agg(\"events\".\"payload\") \
         FROM \"events\" WHERE \"events\".\"payload\" ? $7 AND \"events\".\"payload\" ?| $8 AND \
         \"events\".\"payload\" ?& $9 AND \"events\".\"payload\" @> $10 AND \"events\".\"tags\" <@ $11 \
         AND (\"events\".\"payload\" ->> $12) = $13 GROUP BY \"events\".\"payload\""
    );
    assert_eq!(parameters[0], Value::Text("user".to_owned()));
    assert_eq!(parameters[2], Value::Int4(0));
    assert_eq!(parameters.len(), 13);
}

#[test]
fn integer_type_names_of_casts_match_postgresql() {
    let s = schema();
    let query = Elephant::new()
        .select((
            s.age.cast::<i16>(),
            s.age.cast::<f64>(),
            s.age.cast::<Option<bool>>(),
        ))
        .from(s.users.clone());
    assert_eq!(
        sql(&query).0,
        "SELECT CAST(\"users\".\"age\" AS smallint), CAST(\"users\".\"age\" AS double precision), \
         CAST(\"users\".\"age\" AS boolean) FROM \"users\""
    );
}

#[test]
fn text_functions_on_nullable_text_stay_nullable() {
    let s = schema();
    let lowered: Expression<Option<String>> = lower(&s.nickname);
    let length: Expression<Option<i32>> = length(&s.nickname);
    let query = Elephant::new()
        .select((lowered, length))
        .from(s.users.clone());
    assert!(query.to_sql().is_ok());
}
