//! `#[derive(PgNewtype)]`: tuple structs stored as the type of their field.

use elephant::{Connection, Elephant, PgNewtype, PostgresType, SqlType, Table, TableSchema, Value};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PgNewtype)]
pub struct UserId(i64);

#[derive(Clone, Debug, PartialEq, PgNewtype)]
pub struct Email(pub String);

#[derive(Debug, PartialEq, Table)]
#[table(name = "newtype_users")]
pub struct User {
    #[column(primary_key)]
    pub id: UserId,
    pub email: Email,
    pub referrer: Option<UserId>,
}

#[test]
fn a_newtype_has_the_sql_type_of_its_field() {
    fn mapping<T: PostgresType>() -> (SqlType, bool) {
        (T::SQL_TYPE, T::NULLABLE)
    }
    assert_eq!(mapping::<UserId>(), (SqlType::BigInt, false));
    assert_eq!(mapping::<Option<Email>>(), (SqlType::Text, true));

    let columns = <User as TableSchema>::columns();
    assert_eq!(columns[0].sql_type(), SqlType::BigInt);
    assert!(!columns[0].is_nullable());
    assert_eq!(columns[2].sql_type(), SqlType::BigInt);
    assert!(columns[2].is_nullable());
}

#[test]
fn a_newtype_is_bound_as_the_value_of_its_field() {
    assert_eq!(Value::from(UserId(7)), Value::Int8(7));

    let query = Elephant::new()
        .select(User::email)
        .from(User::table())
        .where_(User::id.eq(UserId(7)).and(User::referrer.eq(UserId(3))))
        .to_sql()
        .expect("compiles");
    assert_eq!(
        query.sql,
        r#"SELECT "newtype_users"."email" FROM "newtype_users" WHERE "newtype_users"."id" = $1 AND "newtype_users"."referrer" = $2"#
    );
    assert_eq!(query.parameters, vec![Value::Int8(7), Value::Int8(3)]);
}

async fn connect() -> Connection {
    Connection::connect(
        &std::env::var("ELEPHANT_TEST_DATABASE_URL")
            .expect("set ELEPHANT_TEST_DATABASE_URL to run PostgreSQL tests"),
    )
    .await
    .expect("connect to the test database")
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn newtypes_round_trip_through_a_table() -> Result<(), elephant::Error> {
    let mut connection = connect().await;
    let sql = Elephant::new();
    sql.raw(
        "CREATE TEMPORARY TABLE newtype_users (
            id bigint PRIMARY KEY, email text NOT NULL, referrer bigint)",
    )
    .execute(&mut connection)
    .await?;

    sql.insert_into(User::table())
        .values((
            User::id.set(UserId(1)),
            User::email.set(Email("ana@example.com".to_owned())),
            User::referrer.set(None::<UserId>),
        ))
        .execute(&mut connection)
        .await?;
    sql.insert_into(User::table())
        .values((
            User::id.set(UserId(2)),
            User::email.set(Email("bia@example.com".to_owned())),
            User::referrer.set(UserId(1)),
        ))
        .execute(&mut connection)
        .await?;

    let referred: Vec<User> = sql
        .select_all()
        .from(User::table())
        .where_(User::referrer.eq(UserId(1)))
        .all_as(&mut connection)
        .await?;
    assert_eq!(
        referred,
        vec![User {
            id: UserId(2),
            email: Email("bia@example.com".to_owned()),
            referrer: Some(UserId(1)),
        }]
    );

    let ids: Vec<UserId> = sql
        .select(User::id)
        .from(User::table())
        .order_by(User::id.asc())
        .all(&mut connection)
        .await?;
    assert_eq!(ids, vec![UserId(1), UserId(2)]);
    Ok(())
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn a_newtype_reads_a_domain_over_its_field_type() -> Result<(), elephant::Error> {
    let mut connection = connect().await;
    let sql = Elephant::new();
    sql.raw("CREATE DOMAIN pg_temp.newtype_email AS text CHECK (VALUE LIKE '%@%')")
        .execute(&mut connection)
        .await?;
    let row = sql
        .raw("SELECT $1::pg_temp.newtype_email")
        .bind(Email("ana@example.com".to_owned()))
        .one(&mut connection)
        .await?;
    assert_eq!(
        row.get::<Email, _>(0).ok(),
        Some(Email("ana@example.com".to_owned()))
    );

    sql.raw("CREATE TEMPORARY TABLE newtype_contacts (email pg_temp.newtype_email NOT NULL)")
        .execute(&mut connection)
        .await?;
    sql.raw("INSERT INTO newtype_contacts VALUES ($1)")
        .bind(Email("bia@example.com".to_owned()))
        .execute(&mut connection)
        .await?;
    let stored = sql
        .raw("SELECT email FROM newtype_contacts")
        .one(&mut connection)
        .await?;
    assert_eq!(
        stored.get::<Email, _>(0).ok(),
        Some(Email("bia@example.com".to_owned()))
    );

    let rejected = sql
        .raw("SELECT $1::pg_temp.newtype_email")
        .bind(Email("not an email".to_owned()))
        .one(&mut connection)
        .await;
    assert_eq!(
        rejected
            .err()
            .and_then(|error| error.as_database_error().map(|e| e.code().to_owned())),
        Some("23514".to_owned())
    );
    Ok(())
}
