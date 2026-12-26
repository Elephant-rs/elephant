//! `#[elephant::test]` and `#[elephant::main]` start the Tokio runtime for
//! the application. `main` is covered by the crate documentation's
//! examples, which are compiled and run as doctests.

use std::time::Duration;

use elephant::{Connection, Elephant};

#[elephant::test]
async fn an_async_test_runs_to_completion() {
    let value = std::future::ready(41).await + 1;
    assert_eq!(value, 42);
}

#[elephant::test]
async fn the_question_mark_returns_the_declared_error() -> Result<(), std::num::ParseIntError> {
    let parsed: i32 = "7".parse()?;
    assert_eq!(parsed, 7);
    Ok(())
}

// Elephant's own timers and I/O need the runtime's drivers enabled. The
// server is a local listener that closes each connection at once, so the
// connection fails quickly without depending on the machine's network.
#[elephant::test]
async fn timers_and_network_work_inside_the_runtime() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind a local port");
    let port = listener.local_addr().expect("local address").port();
    std::thread::spawn(move || {
        if let Ok((stream, _)) = listener.accept() {
            drop(stream);
        }
    });

    let closed = tokio::time::timeout(
        Duration::from_secs(5),
        Connection::connect(&format!("postgres://nobody@127.0.0.1:{port}/none")),
    )
    .await;
    assert!(
        matches!(closed, Ok(Err(_))),
        "a server that closes the connection is an error, before the timeout"
    );
}

#[elephant::test]
#[ignore = "requires PostgreSQL"]
async fn queries_run_on_the_test_runtime() -> Result<(), elephant::Error> {
    let url = std::env::var("ELEPHANT_TEST_DATABASE_URL")
        .expect("set ELEPHANT_TEST_DATABASE_URL to run PostgreSQL tests");
    let mut connection = Connection::connect(&url).await?;
    let row = Elephant::new()
        .raw("SELECT 1 + 1")
        .one(&mut connection)
        .await?;
    assert_eq!(row.get::<i32, _>(0).ok(), Some(2));
    Ok(())
}
