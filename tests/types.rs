//! Round trips of the additional PostgreSQL types: uuid, date and time,
//! interval, numeric, json and jsonb, arrays and enums.
//!
//! Needs the `uuid`, `chrono`, `rust_decimal` and `serde_json` features.
//! The PostgreSQL tests are ignored by default; see `scripts/test-postgres.sh`.

use chrono::{DateTime, NaiveDate, NaiveDateTime, NaiveTime, Utc};
use elephant::{
    Column, Connection, Decode, DecodeError, Elephant, Interval, Json, PgEnum, PostgresType, Row,
    Table, avg, sum,
};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PgEnum)]
#[pg_enum(name = "m08_mood")]
enum Mood {
    Happy,
    #[pg_enum(rename = "meh")]
    SoSo,
    VeryHappy,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Settings {
    theme: String,
    sizes: Vec<i32>,
}

async fn connect() -> Connection {
    Connection::connect(
        &std::env::var("ELEPHANT_TEST_DATABASE_URL")
            .expect("set ELEPHANT_TEST_DATABASE_URL to run PostgreSQL tests"),
    )
    .await
    .expect("connect to the test database")
}

async fn run(connection: &mut Connection, sql: &str) {
    connection
        .execute(&Elephant::new().raw(sql).to_sql())
        .await
        .expect(sql);
}

async fn first_row(connection: &mut Connection, query: elephant::RawQuery) -> Row {
    connection.query(&query.to_sql()).await.unwrap().remove(0)
}

/// Sends `value` and reads it back as the same type.
async fn round_trip<T>(connection: &mut Connection, value: T) -> T
where
    T: Into<elephant::Value> + Decode + Clone,
{
    let row = first_row(connection, Elephant::new().raw("SELECT $1").bind(value)).await;
    row.get(0).unwrap()
}

#[test]
fn schema_names_of_the_new_types() {
    let name = |sql_type: elephant::SqlType| sql_type.name().into_owned();
    assert_eq!(name(Uuid::SQL_TYPE), "uuid");
    assert_eq!(name(NaiveDateTime::SQL_TYPE), "timestamp");
    assert_eq!(name(DateTime::<Utc>::SQL_TYPE), "timestamptz");
    assert_eq!(name(Decimal::SQL_TYPE), "numeric");
    assert_eq!(name(serde_json::Value::SQL_TYPE), "jsonb");
    assert_eq!(name(<Vec<Option<i32>>>::SQL_TYPE), "integer[]");
    assert_eq!(name(<Vec<NaiveDate>>::SQL_TYPE), "date[]");
    assert_eq!(name(Mood::SQL_TYPE), "\"m08_mood\"");
    const { assert!(<Option<Mood>>::NULLABLE) };
}

#[test]
fn enum_values_are_sent_as_their_labels() {
    let table = Table::new("people");
    let mood: Column<Mood> = table.column("mood");
    let query = Elephant::new()
        .select_all()
        .from(table)
        .where_(mood.eq(Mood::SoSo))
        .to_sql()
        .unwrap();
    assert_eq!(
        query.parameters,
        vec![elephant::Value::Text("meh".to_owned())]
    );
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn scalar_types_round_trip_in_binary() {
    let mut connection = connect().await;
    let uuid = Uuid::from_u128(0xfeed_beef_0000_4000_8000_0123_4567_89ab);
    assert_eq!(round_trip(&mut connection, uuid).await, uuid);

    for date in [
        NaiveDate::from_ymd_opt(1, 1, 1).unwrap(),
        NaiveDate::from_ymd_opt(1999, 12, 31).unwrap(),
        NaiveDate::from_ymd_opt(9999, 12, 31).unwrap(),
    ] {
        assert_eq!(round_trip(&mut connection, date).await, date);
    }
    let time = NaiveTime::from_hms_micro_opt(23, 59, 59, 999_999).unwrap();
    assert_eq!(round_trip(&mut connection, time).await, time);
    let timestamp = NaiveDate::from_ymd_opt(2024, 2, 29)
        .unwrap()
        .and_hms_micro_opt(12, 30, 0, 123_456)
        .unwrap();
    assert_eq!(round_trip(&mut connection, timestamp).await, timestamp);
    assert_eq!(
        round_trip(&mut connection, timestamp.and_utc()).await,
        timestamp.and_utc()
    );
    let interval = Interval::new(14, -3, 3_600_000_001);
    assert_eq!(round_trip(&mut connection, interval).await, interval);

    for text in [
        "0",
        "-0.0001",
        "12345678901234567890.12345678",
        "79228162514264337593543950335",
    ] {
        let decimal: Decimal = text.parse().unwrap();
        assert_eq!(
            round_trip(&mut connection, decimal).await,
            decimal,
            "{text}"
        );
    }

    let json = serde_json::json!({"name": "olá", "tags": [1, null, true], "nested": {"a": 1.5}});
    assert_eq!(round_trip(&mut connection, json.clone()).await, json);
    let settings = Settings {
        theme: "dark".to_owned(),
        sizes: vec![1, 2],
    };
    assert_eq!(
        round_trip(&mut connection, Json(settings.clone())).await,
        Json(settings)
    );
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn values_postgresql_has_and_rust_types_lack_are_decode_errors() {
    let mut connection = connect().await;
    for sql in [
        "SELECT 'infinity'::timestamp",
        "SELECT '-infinity'::date",
        "SELECT '24:00:00'::time",
        "SELECT 'NaN'::numeric",
        "SELECT 1e40::numeric",
        "SELECT 0.00000000000000000000000000001::numeric",
    ] {
        let row = first_row(&mut connection, Elephant::new().raw(sql)).await;
        let error = match sql {
            s if s.contains("timestamp") => row.get::<NaiveDateTime, _>(0).unwrap_err(),
            s if s.contains("date") => row.get::<NaiveDate, _>(0).unwrap_err(),
            s if s.contains("time") => row.get::<NaiveTime, _>(0).unwrap_err(),
            _ => row.get::<Decimal, _>(0).unwrap_err(),
        };
        assert!(
            matches!(error, DecodeError::InvalidValue { .. }),
            "{sql}: {error}"
        );
    }
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn arrays_round_trip_including_empty_and_null_elements() {
    let mut connection = connect().await;
    assert_eq!(
        round_trip(&mut connection, Vec::<i32>::new()).await,
        Vec::<i32>::new()
    );
    assert_eq!(
        round_trip(&mut connection, vec![Some(1_i64), None, Some(i64::MIN)]).await,
        vec![Some(1), None, Some(i64::MIN)]
    );
    assert_eq!(
        round_trip(&mut connection, vec!["a".to_owned(), "olá".to_owned()]).await,
        vec!["a", "olá"]
    );
    let uuids = vec![Uuid::nil(), Uuid::max()];
    assert_eq!(round_trip(&mut connection, uuids.clone()).await, uuids);
    let decimals: Vec<Decimal> = vec!["1.5".parse().unwrap(), "-2".parse().unwrap()];
    assert_eq!(
        round_trip(&mut connection, decimals.clone()).await,
        decimals
    );
    let dates = vec![NaiveDate::from_ymd_opt(2020, 1, 1).unwrap()];
    assert_eq!(round_trip(&mut connection, dates.clone()).await, dates);
    let documents = vec![Json(vec![1]), Json(vec![2, 3])];
    assert_eq!(
        round_trip(&mut connection, documents.clone()).await,
        documents
    );
    assert_eq!(
        round_trip(&mut connection, vec![vec![1_u8, 2], vec![]]).await,
        vec![vec![1_u8, 2], vec![]]
    );

    let row = first_row(
        &mut connection,
        Elephant::new().raw("SELECT ARRAY['a', NULL]::varchar[]"),
    )
    .await;
    assert_eq!(
        row.get::<Vec<Option<String>>, _>(0).unwrap(),
        vec![Some("a".to_owned()), None]
    );
    let row = first_row(
        &mut connection,
        Elephant::new().raw("SELECT ARRAY[[1, 2], [3, 4]]"),
    )
    .await;
    assert!(
        row.get::<Vec<i32>, _>(0).is_err(),
        "multidimensional arrays are not supported"
    );
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn json_values_fill_json_and_jsonb_columns() {
    let mut connection = connect().await;
    run(
        &mut connection,
        "CREATE TEMPORARY TABLE m08_documents (plain json, document jsonb)",
    )
    .await;
    let value = serde_json::json!({"k": [1, 2]});
    connection
        .execute(
            &Elephant::new()
                .raw("INSERT INTO m08_documents VALUES ($1, $2)")
                .bind(value.clone())
                .bind(Json(vec!["x"]))
                .to_sql(),
        )
        .await
        .unwrap();
    let row = first_row(
        &mut connection,
        Elephant::new().raw("SELECT plain, document FROM m08_documents"),
    )
    .await;
    assert_eq!(row.get::<serde_json::Value, _>(0).unwrap(), value);
    assert_eq!(
        row.get::<Json<serde_json::Value>, _>(0).unwrap(),
        Json(value.clone())
    );
    assert_eq!(
        row.get::<Json<Vec<String>>, _>(1).unwrap(),
        Json(vec!["x".to_owned()])
    );
    let row = first_row(
        &mut connection,
        Elephant::new().raw("SELECT ARRAY[plain, plain] FROM m08_documents"),
    )
    .await;
    assert_eq!(
        row.get::<Vec<serde_json::Value>, _>(0).unwrap(),
        [value.clone(), value]
    );
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn enums_round_trip_through_typed_columns() {
    let mut connection = connect().await;
    run(
        &mut connection,
        "CREATE TYPE pg_temp.m08_mood AS ENUM ('happy', 'meh', 'very_happy')",
    )
    .await;
    run(
        &mut connection,
        "CREATE TEMPORARY TABLE m08_people (name text, mood pg_temp.m08_mood)",
    )
    .await;

    let people = Table::new("m08_people");
    let name: Column<String> = people.column("name");
    let mood: Column<Option<Mood>> = people.column("mood");
    for (person, feeling) in [
        ("ana", Some(Mood::VeryHappy)),
        ("bo", Some(Mood::SoSo)),
        ("cy", None),
    ] {
        Elephant::new()
            .insert_into(people.clone())
            .values((name.set(person), mood.set(feeling)))
            .execute(&mut connection)
            .await
            .unwrap();
    }
    let rows: Vec<(String, Option<Mood>)> = Elephant::new()
        .select((&name, &mood))
        .from(people.clone())
        .where_(mood.ne(Mood::Happy).or(mood.is_null()))
        .order_by(name.asc())
        .all(&mut connection)
        .await
        .unwrap();
    assert_eq!(
        rows,
        vec![
            ("ana".to_owned(), Some(Mood::VeryHappy)),
            ("bo".to_owned(), Some(Mood::SoSo)),
            ("cy".to_owned(), None)
        ]
    );

    let row = first_row(&mut connection, Elephant::new().raw("SELECT 'sad'::text")).await;
    assert!(matches!(
        row.get::<Mood, _>(0),
        Err(DecodeError::InvalidValue { .. })
    ));
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn bigint_sums_and_integer_averages_are_numeric() {
    let mut connection = connect().await;
    run(
        &mut connection,
        "CREATE TEMPORARY TABLE m08_amounts (small integer, big bigint)",
    )
    .await;
    run(
        &mut connection,
        "INSERT INTO m08_amounts VALUES (1, 9223372036854775807), (2, 9223372036854775807)",
    )
    .await;
    let amounts = Table::new("m08_amounts");
    let small: Column<i32> = amounts.column("small");
    let big: Column<i64> = amounts.column("big");
    let (total, average): (Decimal, Decimal) = Elephant::new()
        .select((sum(&big), avg(&small)))
        .from(amounts)
        .one(&mut connection)
        .await
        .unwrap();
    assert_eq!(total, "18446744073709551614".parse::<Decimal>().unwrap());
    assert_eq!(average, "1.5".parse::<Decimal>().unwrap());
}
