//! `for_keys`: the related rows of many parents in one query.

use elephant::{CompileError, Connection, Elephant, Error, PgNewtype, Table, Value};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PgNewtype)]
pub struct UserId(i64);

#[derive(Debug, PartialEq, Table)]
#[table(name = "for_keys_users")]
pub struct User {
    #[column(primary_key)]
    pub id: UserId,
    pub name: String,
}

#[derive(Debug, PartialEq, Table)]
#[table(name = "for_keys_posts")]
pub struct Post {
    #[column(primary_key)]
    pub id: i64,
    #[column(references = "for_keys_users.id")]
    pub user_id: UserId,
    pub title: String,
    pub reviewer_id: Option<UserId>,
}

#[test]
fn the_key_is_selected_first_and_matched_with_one_array_parameter() {
    let query = Elephant::new()
        .select((Post::id, Post::title))
        .from(Post::table())
        .where_(Post::title.ne(""))
        .for_keys(&Post::user_id, [UserId(2), UserId(1), UserId(2)]);
    let compiled = query.to_sql().expect("compiles");
    assert_eq!(
        compiled.sql,
        r#"SELECT "for_keys_posts"."user_id", "for_keys_posts"."id", "for_keys_posts"."title" FROM "for_keys_posts" WHERE "for_keys_posts"."title" <> $1 AND "for_keys_posts"."user_id" = ANY ($2)"#
    );
    let Value::Array(keys) = &compiled.parameters[1] else {
        panic!("the keys are one array parameter");
    };
    assert_eq!(keys.elements(), &[Value::Int8(2), Value::Int8(1)]);
}

#[test]
fn a_set_operation_cannot_be_loaded_for_keys() {
    let sql = Elephant::new();
    let query = sql
        .select(Post::id)
        .from(Post::table())
        .union(sql.select(Post::id).from(Post::table()))
        .for_keys(&Post::user_id, [UserId(1)]);
    assert_eq!(
        query.to_sql().err(),
        Some(CompileError::KeysWithSetOperation)
    );
}

async fn connect() -> Connection {
    Connection::connect(
        &std::env::var("ELEPHANT_TEST_DATABASE_URL")
            .expect("set ELEPHANT_TEST_DATABASE_URL to run PostgreSQL tests"),
    )
    .await
    .expect("connect to the test database")
}

async fn seed(connection: &mut Connection) -> Result<(), Error> {
    let sql = Elephant::new();
    for statement in [
        "CREATE TEMPORARY TABLE for_keys_users (id bigint PRIMARY KEY, name text NOT NULL)",
        "CREATE TEMPORARY TABLE for_keys_posts (
            id bigint PRIMARY KEY,
            user_id bigint NOT NULL REFERENCES for_keys_users (id),
            title text NOT NULL,
            reviewer_id bigint REFERENCES for_keys_users (id))",
        "INSERT INTO for_keys_users VALUES (1, 'Ana'), (2, 'Bia'), (3, 'Caio')",
        "INSERT INTO for_keys_posts VALUES
            (10, 1, 'first', 2), (11, 2, 'hello', NULL), (12, 1, 'second', 2), (13, 1, 'third', NULL)",
    ] {
        sql.raw(statement).execute(&mut *connection).await?;
    }
    Ok(())
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn one_to_many_loads_the_children_of_every_parent() -> Result<(), Error> {
    let mut connection = connect().await;
    seed(&mut connection).await?;
    let sql = Elephant::new();

    let users: Vec<User> = sql
        .select_all()
        .from(User::table())
        .order_by(User::id.asc())
        .all_as(&mut connection)
        .await?;
    let mut posts = sql
        .select_all()
        .from(Post::table())
        .order_by(Post::id.desc())
        .for_keys(&Post::user_id, users.iter().map(|user| user.id))
        .all_as::<Post>(&mut connection)
        .await?;

    let titles = |posts: &[Post]| {
        posts
            .iter()
            .map(|post| post.title.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(titles(posts.of(&UserId(1))), ["third", "second", "first"]);
    assert_eq!(titles(posts.of(&UserId(2))), ["hello"]);
    assert!(posts.of(&UserId(3)).is_empty(), "a parent without children");

    let taken = posts.take(&UserId(2));
    assert_eq!(taken.len(), 1);
    assert!(posts.of(&UserId(2)).is_empty());
    Ok(())
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn many_to_one_loads_each_parent_once() -> Result<(), Error> {
    let mut connection = connect().await;
    seed(&mut connection).await?;
    let sql = Elephant::new();

    let posts: Vec<Post> = sql
        .select_all()
        .from(Post::table())
        .order_by(Post::id.asc())
        .all_as(&mut connection)
        .await?;
    let authors = sql
        .select_all()
        .from(User::table())
        .for_keys(&User::id, posts.iter().map(|post| post.user_id))
        .all_as::<User>(&mut connection)
        .await?;

    let names: Vec<&str> = posts
        .iter()
        .filter_map(|post| authors.of(&post.user_id).first())
        .map(|author| author.name.as_str())
        .collect();
    assert_eq!(names, ["Ana", "Bia", "Ana", "Ana"]);
    assert_eq!(authors.into_map().len(), 2);
    Ok(())
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn a_typed_projection_and_a_nullable_key() -> Result<(), Error> {
    let mut connection = connect().await;
    seed(&mut connection).await?;
    let sql = Elephant::new();

    let reviewed = sql
        .select((Post::id, Post::title))
        .from(Post::table())
        .order_by(Post::id.asc())
        .for_keys(&Post::reviewer_id, [Some(UserId(2)), Some(UserId(3))])
        .all(&mut connection)
        .await?;
    assert_eq!(
        reviewed.of(&Some(UserId(2))),
        &[(10, "first".to_owned()), (12, "second".to_owned())]
    );
    assert!(reviewed.of(&Some(UserId(3))).is_empty());
    assert!(reviewed.of(&None).is_empty(), "NULL never matches ANY");
    Ok(())
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn no_keys_match_no_rows() -> Result<(), Error> {
    let mut connection = connect().await;
    seed(&mut connection).await?;
    let posts = Elephant::new()
        .select_all()
        .from(Post::table())
        .for_keys(&Post::user_id, Vec::<UserId>::new())
        .all_as::<Post>(&mut connection)
        .await?;
    assert!(posts.into_map().is_empty());
    Ok(())
}
