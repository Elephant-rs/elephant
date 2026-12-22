use elephant::{CompileError, Elephant, SelectQuery, Table, Value, avg, count, max, min, sum};

struct Users {
    table: Table,
    id: elephant::Column<i32>,
    name: elephant::Column<String>,
    email: elephant::Column<String>,
    active: elephant::Column<bool>,
    admin: elephant::Column<bool>,
    age: elephant::Column<i32>,
    created_at: elephant::Column<i64>,
    deleted_at: elephant::Column<i64>,
}

impl Users {
    fn new(table: Table) -> Self {
        Self {
            id: table.column("id"),
            name: table.column("name"),
            email: table.column("email"),
            active: table.column("active"),
            admin: table.column("admin"),
            age: table.column("age"),
            created_at: table.column("created_at"),
            deleted_at: table.column("deleted_at"),
            table,
        }
    }
}

struct Posts {
    table: Table,
    id: elephant::Column<i32>,
    user_id: elephant::Column<i32>,
    title: elephant::Column<String>,
}

impl Posts {
    fn new() -> Self {
        let table = Table::new("posts");
        Self {
            id: table.column("id"),
            user_id: table.column("user_id"),
            title: table.column("title"),
            table,
        }
    }
}

struct Orders {
    table: Table,
    total: elephant::Column<f64>,
    quantity: elephant::Column<i32>,
}

impl Orders {
    fn new() -> Self {
        let table = Table::new("orders");
        Self {
            total: table.column("total"),
            quantity: table.column("quantity"),
            table,
        }
    }
}

fn users() -> Users {
    Users::new(Table::new("users"))
}

#[test]
fn definition_of_done_query() {
    let db = Elephant::new();
    let users = users();
    let posts = Posts::new();

    let query = db
        .select((&users.id, &users.name, count(&posts.id).alias("post_count")))
        .from(users.table.clone())
        .left_join(posts.table.clone(), posts.user_id.eq(&users.id))
        .where_(users.active.eq(true).and(users.age.gte(18)))
        .group_by((&users.id, &users.name))
        .having(count(&posts.id).gt(2))
        .order_by(users.created_at.desc())
        .limit(20);

    let compiled = query.to_sql().unwrap();

    assert_eq!(
        compiled.sql,
        concat!(
            "SELECT \"users\".\"id\", \"users\".\"name\", COUNT(\"posts\".\"id\") AS \"post_count\"",
            " FROM \"users\"",
            " LEFT JOIN \"posts\" ON \"posts\".\"user_id\" = \"users\".\"id\"",
            " WHERE \"users\".\"active\" = $1 AND \"users\".\"age\" >= $2",
            " GROUP BY \"users\".\"id\", \"users\".\"name\"",
            " HAVING COUNT(\"posts\".\"id\") > $3",
            " ORDER BY \"users\".\"created_at\" DESC",
            " LIMIT 20",
        )
    );
    assert_eq!(
        compiled.parameters,
        vec![Value::Bool(true), Value::Int4(18), Value::Int8(2)]
    );
}

#[test]
fn projection_preserves_rust_types() {
    let db = Elephant::new();
    let users = users();
    let posts = Posts::new();

    let single: SelectQuery<i32> = db.select(&users.id);
    let tuple: SelectQuery<(i32, String, bool)> =
        db.select((&users.id, &users.name, &users.active));
    let aggregate: SelectQuery<(String, i64)> =
        db.select((&users.name, count(&posts.id).alias("n")));

    assert_eq!(
        single.from(users.table.clone()).to_sql().unwrap().sql,
        "SELECT \"users\".\"id\" FROM \"users\""
    );
    assert_eq!(
        tuple.from(users.table.clone()).to_sql().unwrap().sql,
        "SELECT \"users\".\"id\", \"users\".\"name\", \"users\".\"active\" FROM \"users\""
    );
    assert_eq!(
        aggregate.from(users.table).to_sql().unwrap().sql,
        "SELECT \"users\".\"name\", COUNT(\"posts\".\"id\") AS \"n\" FROM \"users\""
    );
}

#[test]
fn owned_columns_can_be_projected() {
    let users = users();
    let query = Elephant::new()
        .select((users.id, users.name))
        .from(users.table);

    assert_eq!(
        query.to_sql().unwrap().sql,
        "SELECT \"users\".\"id\", \"users\".\"name\" FROM \"users\""
    );
}

#[test]
fn null_predicates_never_compare_with_null() {
    let users = users();

    let query = Elephant::new()
        .select_all()
        .from(users.table.clone())
        .where_(users.deleted_at.is_null().or(users.email.is_not_null()))
        .to_sql()
        .unwrap();

    assert_eq!(
        query.sql,
        "SELECT * FROM \"users\" WHERE \"users\".\"deleted_at\" IS NULL OR \"users\".\"email\" IS NOT NULL"
    );
    assert!(query.parameters.is_empty());
    assert!(!query.sql.contains("= NULL"));
}

#[test]
fn like_and_ilike_bind_their_patterns() {
    let users = users();

    let query = Elephant::new()
        .select(&users.id)
        .from(users.table.clone())
        .where_(
            users
                .name
                .like("John%")
                .and(users.email.ilike("%@EXAMPLE.com")),
        )
        .to_sql()
        .unwrap();

    assert_eq!(
        query.sql,
        "SELECT \"users\".\"id\" FROM \"users\" WHERE \"users\".\"name\" LIKE $1 AND \"users\".\"email\" ILIKE $2"
    );
    assert_eq!(
        query.parameters,
        vec![
            Value::Text("John%".to_owned()),
            Value::Text("%@EXAMPLE.com".to_owned())
        ]
    );
}

#[test]
fn in_binds_values_in_input_order() {
    let users = users();

    let one = Elephant::new()
        .select_all()
        .from(users.table.clone())
        .where_(users.id.in_([7]))
        .to_sql()
        .unwrap();
    let many = Elephant::new()
        .select_all()
        .from(users.table.clone())
        .where_(users.active.eq(true).and(users.id.in_(vec![3, 1, 2])))
        .to_sql()
        .unwrap();

    assert_eq!(
        one.sql,
        "SELECT * FROM \"users\" WHERE \"users\".\"id\" IN ($1)"
    );
    assert_eq!(one.parameters, vec![Value::Int4(7)]);
    assert_eq!(
        many.sql,
        "SELECT * FROM \"users\" WHERE \"users\".\"active\" = $1 AND \"users\".\"id\" IN ($2, $3, $4)"
    );
    assert_eq!(
        many.parameters,
        vec![
            Value::Bool(true),
            Value::Int4(3),
            Value::Int4(1),
            Value::Int4(2)
        ]
    );
}

#[test]
fn empty_in_is_always_false_and_keeps_the_predicate() {
    let users = users();
    let no_ids: [i32; 0] = [];

    let query = Elephant::new()
        .select_all()
        .from(users.table.clone())
        .where_(users.id.in_(no_ids).or(users.admin.eq(true)))
        .to_sql()
        .unwrap();

    assert_eq!(
        query.sql,
        "SELECT * FROM \"users\" WHERE FALSE OR \"users\".\"admin\" = $1"
    );
    assert_eq!(query.parameters, vec![Value::Bool(true)]);
    assert!(!query.sql.contains("IN ()"));
}

#[test]
fn nested_logical_grouping_is_preserved() {
    let users = users();

    let query = Elephant::new()
        .select_all()
        .from(users.table.clone())
        .where_(
            users
                .active
                .eq(true)
                .and(users.age.gte(18).or(users.admin.eq(true))),
        )
        .to_sql()
        .unwrap();

    assert_eq!(
        query.sql,
        "SELECT * FROM \"users\" WHERE \"users\".\"active\" = $1 AND (\"users\".\"age\" >= $2 OR \"users\".\"admin\" = $3)"
    );
}

#[test]
fn ordering_limit_and_offset() {
    let users = users();

    let query = Elephant::new()
        .select(&users.id)
        .from(users.table.clone())
        .order_by((users.created_at.desc(), users.name.asc()))
        .limit(20)
        .offset(40)
        .to_sql()
        .unwrap();

    assert_eq!(
        query.sql,
        "SELECT \"users\".\"id\" FROM \"users\" ORDER BY \"users\".\"created_at\" DESC, \"users\".\"name\" ASC LIMIT 20 OFFSET 40"
    );
}

#[test]
fn distinct_and_distinct_on() {
    let users = users();

    let distinct = Elephant::new()
        .select(&users.email)
        .distinct()
        .from(users.table.clone())
        .to_sql()
        .unwrap();
    let distinct_on = Elephant::new()
        .select((&users.email, &users.name))
        .distinct_on((&users.email, &users.name))
        .from(users.table.clone())
        .order_by((users.email.asc(), users.name.asc(), users.created_at.desc()))
        .to_sql()
        .unwrap();

    assert_eq!(
        distinct.sql,
        "SELECT DISTINCT \"users\".\"email\" FROM \"users\""
    );
    assert_eq!(
        distinct_on.sql,
        "SELECT DISTINCT ON (\"users\".\"email\", \"users\".\"name\") \"users\".\"email\", \"users\".\"name\" FROM \"users\" ORDER BY \"users\".\"email\" ASC, \"users\".\"name\" ASC, \"users\".\"created_at\" DESC"
    );
}

#[test]
fn table_aliases_qualify_columns_by_alias() {
    let u = Users::new(Table::new("users").alias("u"));

    let query = Elephant::new()
        .select((&u.id, &u.name))
        .from(u.table.clone())
        .where_(u.active.eq(true))
        .to_sql()
        .unwrap();

    assert_eq!(
        query.sql,
        "SELECT \"u\".\"id\", \"u\".\"name\" FROM \"users\" AS \"u\" WHERE \"u\".\"active\" = $1"
    );
}

#[test]
fn schema_qualified_tables_can_be_aliased() {
    let u = Users::new(Table::with_schema("auth", "users").alias("u"));

    let query = Elephant::new()
        .select(&u.id)
        .from(u.table.clone())
        .to_sql()
        .unwrap();

    assert_eq!(
        query.sql,
        "SELECT \"u\".\"id\" FROM \"auth\".\"users\" AS \"u\""
    );
}

#[test]
fn aliases_are_escaped_identifiers_not_parameters() {
    let u = Users::new(Table::new("users").alias("we\"ird"));

    let query = Elephant::new()
        .select(u.id.alias("user\" id"))
        .from(u.table.clone())
        .to_sql()
        .unwrap();

    assert_eq!(
        query.sql,
        "SELECT \"we\"\"ird\".\"id\" AS \"user\"\" id\" FROM \"users\" AS \"we\"\"ird\""
    );
    assert!(query.parameters.is_empty());
}

#[test]
fn self_join_through_aliases() {
    let parent = Users::new(Table::new("users").alias("parent"));
    let child = Users::new(Table::new("users").alias("child"));

    let query = Elephant::new()
        .select((&child.name, parent.name.alias("parent_name")))
        .from(child.table.clone())
        .inner_join(parent.table.clone(), child.age.lt(&parent.age))
        .to_sql()
        .unwrap();

    assert_eq!(
        query.sql,
        "SELECT \"child\".\"name\", \"parent\".\"name\" AS \"parent_name\" FROM \"users\" AS \"child\" INNER JOIN \"users\" AS \"parent\" ON \"child\".\"age\" < \"parent\".\"age\""
    );
}

#[test]
fn all_join_kinds_compile_with_column_conditions() {
    let users = users();
    let posts = Posts::new();
    let condition = posts.user_id.eq(&users.id);

    let cases = [
        (
            Elephant::new()
                .select_all()
                .from(users.table.clone())
                .inner_join(posts.table.clone(), condition.clone()),
            "INNER JOIN",
        ),
        (
            Elephant::new()
                .select_all()
                .from(users.table.clone())
                .left_join(posts.table.clone(), condition.clone()),
            "LEFT JOIN",
        ),
        (
            Elephant::new()
                .select_all()
                .from(users.table.clone())
                .right_join(posts.table.clone(), condition.clone()),
            "RIGHT JOIN",
        ),
        (
            Elephant::new()
                .select_all()
                .from(users.table.clone())
                .full_join(posts.table.clone(), condition),
            "FULL JOIN",
        ),
    ];

    for (query, keyword) in cases {
        let compiled = query.to_sql().unwrap();
        assert_eq!(
            compiled.sql,
            format!(
                "SELECT * FROM \"users\" {keyword} \"posts\" ON \"posts\".\"user_id\" = \"users\".\"id\""
            )
        );
        assert!(compiled.parameters.is_empty());
    }
}

#[test]
fn multiple_joins_keep_their_order_and_bindings() {
    let users = users();
    let posts = Posts::new();
    let comments = Table::new("comments");
    let comment_post_id = comments.column::<i32>("post_id");

    let query = Elephant::new()
        .select(&posts.title)
        .from(users.table.clone())
        .inner_join(
            posts.table.clone(),
            posts.user_id.eq(&users.id).and(posts.title.ne("draft")),
        )
        .left_join(comments.clone(), comment_post_id.eq(&posts.id))
        .where_(users.active.eq(true))
        .to_sql()
        .unwrap();

    assert_eq!(
        query.sql,
        "SELECT \"posts\".\"title\" FROM \"users\" INNER JOIN \"posts\" ON \"posts\".\"user_id\" = \"users\".\"id\" AND \"posts\".\"title\" <> $1 LEFT JOIN \"comments\" ON \"comments\".\"post_id\" = \"posts\".\"id\" WHERE \"users\".\"active\" = $2"
    );
    assert_eq!(
        query.parameters,
        vec![Value::Text("draft".to_owned()), Value::Bool(true)]
    );
}

#[test]
fn column_to_column_comparison_creates_no_binding() {
    let users = users();
    let posts = Posts::new();

    let query = Elephant::new()
        .select_all()
        .from(posts.table.clone())
        .where_(posts.user_id.eq(&users.id))
        .to_sql()
        .unwrap();

    assert_eq!(
        query.sql,
        "SELECT * FROM \"posts\" WHERE \"posts\".\"user_id\" = \"users\".\"id\""
    );
    assert!(query.parameters.is_empty());
}

#[test]
fn aggregate_functions() {
    let orders = Orders::new();

    let query: SelectQuery<(i64, f64, f64, f64, f64, i64)> = Elephant::new().select((
        count(&orders.total),
        sum(&orders.total),
        avg(&orders.total),
        min(&orders.total),
        max(&orders.total),
        sum(&orders.quantity),
    ));

    assert_eq!(
        query.from(orders.table.clone()).to_sql().unwrap().sql,
        "SELECT COUNT(\"orders\".\"total\"), SUM(\"orders\".\"total\"), AVG(\"orders\".\"total\"), MIN(\"orders\".\"total\"), MAX(\"orders\".\"total\"), SUM(\"orders\".\"quantity\") FROM \"orders\""
    );
}

#[test]
fn aggregates_in_having_and_order_by_use_normal_bindings() {
    let orders = Orders::new();
    let customer = orders.table.column::<i32>("customer_id");

    let query = Elephant::new()
        .select((&customer, sum(&orders.total).alias("spent")))
        .from(orders.table.clone())
        .where_(orders.quantity.gt(0))
        .group_by(&customer)
        .having(
            sum(&orders.total)
                .gte(100.0)
                .and(max(&orders.total).lt(5000.0)),
        )
        .order_by(sum(&orders.total).desc())
        .to_sql()
        .unwrap();

    assert_eq!(
        query.sql,
        "SELECT \"orders\".\"customer_id\", SUM(\"orders\".\"total\") AS \"spent\" FROM \"orders\" WHERE \"orders\".\"quantity\" > $1 GROUP BY \"orders\".\"customer_id\" HAVING SUM(\"orders\".\"total\") >= $2 AND MAX(\"orders\".\"total\") < $3 ORDER BY SUM(\"orders\".\"total\") DESC"
    );
    assert_eq!(
        query.parameters,
        vec![Value::Int4(0), Value::Float8(100.0), Value::Float8(5000.0)]
    );
}

#[test]
fn subquery_continues_global_parameter_numbering() {
    let db = Elephant::new();
    let users = users();
    let posts = Posts::new();

    let authors = db
        .select(&posts.user_id)
        .from(posts.table.clone())
        .where_(posts.title.ilike("%rust%").and(posts.id.gt(10)));

    let query = db
        .select(&users.name)
        .from(users.table.clone())
        .where_(users.active.eq(true).and(users.id.in_subquery(authors)))
        .limit(5)
        .to_sql()
        .unwrap();

    assert_eq!(
        query.sql,
        "SELECT \"users\".\"name\" FROM \"users\" WHERE \"users\".\"active\" = $1 AND \"users\".\"id\" IN (SELECT \"posts\".\"user_id\" FROM \"posts\" WHERE \"posts\".\"title\" ILIKE $2 AND \"posts\".\"id\" > $3) LIMIT 5"
    );
    assert_eq!(
        query.parameters,
        vec![
            Value::Bool(true),
            Value::Text("%rust%".to_owned()),
            Value::Int4(10)
        ]
    );
}

#[test]
fn bindings_after_a_subquery_continue_numbering() {
    let db = Elephant::new();
    let users = users();
    let posts = Posts::new();

    let authors = db
        .select(&posts.user_id)
        .from(posts.table.clone())
        .where_(posts.id.eq(1));

    let query = db
        .select_all()
        .from(users.table.clone())
        .where_(users.id.in_subquery(authors).and(users.age.gt(30)))
        .to_sql()
        .unwrap();

    assert!(
        query
            .sql
            .ends_with("\"posts\".\"id\" = $1) AND \"users\".\"age\" > $2")
    );
    assert_eq!(query.parameters, vec![Value::Int4(1), Value::Int4(30)]);
}

#[test]
fn expressions_compose_and_can_be_reused() {
    let users = users();
    let active = users.active.eq(true);
    let adult = users.age.gte(18);
    let filter = active.clone().and(adult);

    let filtered = Elephant::new()
        .select_all()
        .from(users.table.clone())
        .where_(filter.clone());
    let counted = Elephant::new()
        .select(count(&users.id))
        .from(users.table.clone())
        .where_(filter.or(active));

    assert_eq!(
        filtered.to_sql().unwrap().sql,
        "SELECT * FROM \"users\" WHERE \"users\".\"active\" = $1 AND \"users\".\"age\" >= $2"
    );
    let counted = counted.to_sql().unwrap();
    assert_eq!(
        counted.sql,
        "SELECT COUNT(\"users\".\"id\") FROM \"users\" WHERE \"users\".\"active\" = $1 AND \"users\".\"age\" >= $2 OR \"users\".\"active\" = $3"
    );
    assert_eq!(
        counted.parameters,
        vec![Value::Bool(true), Value::Int4(18), Value::Bool(true)]
    );
}

#[test]
fn compilation_is_deterministic() {
    let build = || {
        let users = users();
        let posts = Posts::new();
        let db = Elephant::new();
        let inner = db
            .select(&posts.user_id)
            .from(posts.table.clone())
            .where_(posts.title.like("a%"));
        db.select((&users.id, count(&posts.id).alias("c")))
            .from(users.table.clone())
            .left_join(posts.table.clone(), posts.user_id.eq(&users.id))
            .where_(users.id.in_([3, 2, 1]).and(users.id.in_subquery(inner)))
            .group_by(&users.id)
            .having(count(&posts.id).gt(1))
    };

    let first = build();
    assert_eq!(first.to_sql(), first.to_sql());
    assert_eq!(first.to_sql(), build().to_sql());
}

#[test]
fn query_inspection_exposes_sql_and_bindings_without_a_connection() {
    let users = users();
    let query = Elephant::new()
        .select(&users.id)
        .from(users.table.clone())
        .where_(users.email.eq("john@example.com"));

    let compiled = query.to_sql().unwrap();

    assert_eq!(
        compiled.sql,
        "SELECT \"users\".\"id\" FROM \"users\" WHERE \"users\".\"email\" = $1"
    );
    assert_eq!(
        compiled.parameters,
        vec![Value::Text("john@example.com".to_owned())]
    );
    assert!(format!("{query:?}").starts_with("SelectQuery("));
}

#[test]
fn sql_looking_values_remain_parameters_everywhere() {
    let users = users();
    let attack = "'; DROP TABLE users; --";

    let query = Elephant::new()
        .select(&users.id)
        .from(users.table.clone())
        .where_(
            users
                .name
                .like(attack)
                .or(users.email.ilike(attack))
                .or(users.name.in_([attack])),
        )
        .group_by(&users.id)
        .having(count(&users.id).gt(1))
        .to_sql()
        .unwrap();

    assert!(!query.sql.contains("DROP"));
    assert_eq!(query.parameters.len(), 4);
}

#[test]
fn join_without_from_is_a_compile_error() {
    let users = users();
    let posts = Posts::new();

    let result = Elephant::new()
        .select(&users.id)
        .inner_join(posts.table.clone(), posts.user_id.eq(&users.id))
        .to_sql();

    assert_eq!(result, Err(CompileError::JoinWithoutFrom));
}

#[test]
fn wildcard_without_from_is_a_compile_error() {
    assert_eq!(
        Elephant::new().select_all().to_sql(),
        Err(CompileError::WildcardWithoutFrom)
    );
}

#[test]
fn select_without_from_is_valid_for_expressions() {
    let users = users();
    let query = Elephant::new().select(&users.id).to_sql().unwrap();

    assert_eq!(query.sql, "SELECT \"users\".\"id\"");
}
