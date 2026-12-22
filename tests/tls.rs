//! TLS and channel binding tests.
//!
//! The PostgreSQL tests are ignored by default; run them with
//! `scripts/test-postgres.sh start --tls`, then
//! `ELEPHANT_TEST_DATABASE_URL=... ELEPHANT_TEST_TLS_DIR=... cargo test --features tls -- --ignored`.

use std::path::PathBuf;
use std::time::Duration;

use elephant::{
    ChannelBinding, ConnectOptions, Connection, ConnectionError, Elephant, Error, SslMode,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

/// The test database without the URL's query parameters, so that each
/// test chooses its own TLS settings.
fn options() -> ConnectOptions {
    let url = std::env::var("ELEPHANT_TEST_DATABASE_URL")
        .expect("set ELEPHANT_TEST_DATABASE_URL to run PostgreSQL tests");
    let base = url.split('?').next().unwrap_or_default();
    base.parse().expect("valid test database URL")
}

fn tls_file(name: &str) -> PathBuf {
    PathBuf::from(
        std::env::var("ELEPHANT_TEST_TLS_DIR")
            .expect("set ELEPHANT_TEST_TLS_DIR (scripts/test-postgres.sh start --tls)"),
    )
    .join(name)
}

/// Options for the test server's certificate, which names only `localhost`.
fn verified(mode: SslMode) -> ConnectOptions {
    options()
        .host("localhost")
        .ssl_mode(mode)
        .ssl_root_cert(tls_file("ca.crt"))
}

async fn uses_tls(connection: &mut Connection) -> bool {
    let rows = connection
        .query(
            &Elephant::new()
                .raw("SELECT ssl FROM pg_stat_ssl WHERE pid = pg_backend_pid()")
                .to_sql(),
        )
        .await
        .unwrap();
    rows[0].get(0).unwrap()
}

/// A server that answers the TLS request with `answer` and then records the
/// next message it receives.
async fn fake_server(answer: &'static [u8]) -> (u16, tokio::task::JoinHandle<Vec<u8>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut request = [0; 8];
        socket.read_exact(&mut request).await.unwrap();
        assert_eq!(request, [0, 0, 0, 8, 4, 210, 22, 47], "an SSLRequest");
        socket.write_all(answer).await.unwrap();
        let mut next = vec![0; 8];
        let read = tokio::time::timeout(Duration::from_secs(2), socket.read(&mut next))
            .await
            .map_or(0, |read| read.unwrap_or(0));
        next.truncate(read);
        next
    });
    (port, server)
}

fn fake_options(port: u16, mode: SslMode) -> ConnectOptions {
    ConnectOptions::new()
        .host("127.0.0.1")
        .port(port)
        .user("app")
        .ssl_mode(mode)
}

#[tokio::test]
async fn require_fails_against_a_server_without_tls() {
    let (port, server) = fake_server(b"N").await;
    let result = Connection::connect_with(&fake_options(port, SslMode::Require)).await;

    assert!(matches!(
        result,
        Err(Error::Connection(ConnectionError::TlsRefused))
    ));
    assert!(
        server.await.unwrap().is_empty(),
        "nothing sent in plaintext"
    );
}

#[tokio::test]
async fn prefer_continues_without_tls_when_the_server_refuses() {
    let (port, server) = fake_server(b"N").await;
    let _ = Connection::connect_with(&fake_options(port, SslMode::Prefer)).await;

    let startup = server.await.unwrap();
    assert_eq!(
        startup.get(4..8),
        Some([0, 3, 0, 0].as_slice()),
        "a startup message"
    );
}

#[tokio::test]
async fn plaintext_after_the_tls_answer_is_not_accepted() {
    let (port, _server) = fake_server(b"SR\0\0\0\x08\0\0\0\0").await;
    let result = Connection::connect_with(&fake_options(port, SslMode::Require)).await;

    assert!(matches!(
        result,
        Err(Error::Connection(ConnectionError::TlsHandshake(_)))
    ));
}

#[tokio::test]
#[ignore = "requires PostgreSQL with TLS"]
async fn require_encrypts_without_verifying() {
    let mut connection = Connection::connect_with(&options().ssl_mode(SslMode::Require))
        .await
        .unwrap();
    assert!(connection.is_tls());
    assert!(uses_tls(&mut connection).await);
}

#[tokio::test]
#[ignore = "requires PostgreSQL with TLS"]
async fn prefer_encrypts_when_the_server_supports_tls() {
    let connection = Connection::connect_with(&options().ssl_mode(SslMode::Prefer))
        .await
        .unwrap();
    assert!(connection.is_tls());

    let connection = Connection::connect_with(&options().ssl_mode(SslMode::Disable))
        .await
        .unwrap();
    assert!(!connection.is_tls());
}

#[tokio::test]
#[ignore = "requires PostgreSQL with TLS"]
async fn verify_full_accepts_a_trusted_certificate_for_the_host() {
    let mut connection = Connection::connect_with(&verified(SslMode::VerifyFull))
        .await
        .unwrap();
    assert!(uses_tls(&mut connection).await);
}

#[tokio::test]
#[ignore = "requires PostgreSQL with TLS"]
async fn verify_full_rejects_a_certificate_for_another_host() {
    let result = Connection::connect_with(&verified(SslMode::VerifyFull).host("127.0.0.1")).await;
    assert!(matches!(
        result,
        Err(Error::Connection(ConnectionError::TlsHandshake(_)))
    ));
}

#[tokio::test]
#[ignore = "requires PostgreSQL with TLS"]
async fn verify_ca_checks_the_chain_but_not_the_host() {
    Connection::connect_with(&verified(SslMode::VerifyCa).host("127.0.0.1"))
        .await
        .unwrap();
}

#[tokio::test]
#[ignore = "requires PostgreSQL with TLS"]
async fn verification_without_the_test_authority_fails() {
    for mode in [SslMode::VerifyCa, SslMode::VerifyFull] {
        let result = Connection::connect_with(&options().host("localhost").ssl_mode(mode)).await;
        assert!(matches!(
            result,
            Err(Error::Connection(ConnectionError::TlsHandshake(_)))
        ));
    }
}

#[tokio::test]
#[ignore = "requires PostgreSQL with TLS"]
async fn an_unreadable_root_certificate_is_a_configuration_error() {
    let result = Connection::connect_with(
        &options()
            .ssl_mode(SslMode::VerifyFull)
            .ssl_root_cert("/nonexistent/root.crt"),
    )
    .await;
    assert!(matches!(
        result,
        Err(Error::Connection(ConnectionError::TlsConfiguration { .. }))
    ));
}

#[tokio::test]
#[ignore = "requires PostgreSQL with TLS"]
async fn scram_sha_256_plus_binds_to_the_tls_channel() {
    let mut connection = Connection::connect_with(
        &verified(SslMode::VerifyFull).channel_binding(ChannelBinding::Require),
    )
    .await
    .unwrap();
    assert!(uses_tls(&mut connection).await);
}

#[tokio::test]
#[ignore = "requires PostgreSQL with TLS"]
async fn required_channel_binding_fails_without_a_way_to_bind() {
    let without_tls = options()
        .ssl_mode(SslMode::Disable)
        .channel_binding(ChannelBinding::Require);
    let md5_over_tls = verified(SslMode::VerifyFull)
        .user("elephant_md5")
        .channel_binding(ChannelBinding::Require);
    for options in [without_tls, md5_over_tls] {
        assert!(matches!(
            Connection::connect_with(&options).await,
            Err(Error::Connection(
                ConnectionError::ChannelBindingUnavailable
            ))
        ));
    }
}

#[tokio::test]
#[ignore = "requires PostgreSQL with TLS"]
async fn a_client_certificate_authenticates() {
    let certificate = verified(SslMode::VerifyFull)
        .user("elephant_cert")
        .ssl_client_cert(tls_file("client.crt"), tls_file("client.key"));
    let mut connection = Connection::connect_with(&certificate).await.unwrap();
    assert!(uses_tls(&mut connection).await);

    let without = verified(SslMode::VerifyFull).user("elephant_cert");
    let error = Connection::connect_with(&without).await.unwrap_err();
    assert_eq!(
        error.as_database_error().map(|error| error.code()),
        Some("28000")
    );
}

#[tokio::test]
#[ignore = "requires PostgreSQL with TLS"]
async fn cancellation_works_over_tls() {
    let mut connection = Connection::connect_with(&verified(SslMode::VerifyFull))
        .await
        .unwrap();
    let token = connection.cancel_token().unwrap();
    let canceller = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(200)).await;
        token.cancel().await.unwrap();
    });
    let error = connection
        .query(&Elephant::new().raw("SELECT pg_sleep(60)").to_sql())
        .await
        .unwrap_err();
    canceller.await.unwrap();
    assert_eq!(
        error.as_database_error().map(|error| error.code()),
        Some("57014")
    );
}
