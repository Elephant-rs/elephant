# Connections

## Connection URL

```text
postgres://user:password@host:port/database?param=value&param=value
```

`postgresql://` works too. Percent-encode special characters in the user, password and database (`p%40ss` for `p@ss`). Supported parameters:

| Parameter | Meaning |
|---|---|
| `sslmode` | `disable`, `prefer` (default), `require`, `verify-ca`, `verify-full` |
| `sslrootcert` | CA certificate file for `verify-ca` / `verify-full` |
| `sslcert`, `sslkey` | client certificate and key, for certificate authentication |
| `channel_binding` | `disable`, `prefer` (default), `require` (SCRAM-SHA-256-PLUS over TLS) |
| `connect_timeout` | whole seconds; `0` means none |
| `statement_timeout_ms` | a client-side limit per statement, in milliseconds |
| `statement_cache_capacity` | prepared statements kept per connection |
| `application_name` | shown in `pg_stat_activity` |
| `options` | server settings, as libpq: `-c search_path=app -c timezone=UTC` |

An unknown parameter is an error, not ignored: a typo in `sslmode` never silently connects without TLS.

Authentication: SCRAM-SHA-256 (with channel binding over TLS), MD5, password, trust and client certificates.

## Options in code

[`ConnectOptions`](crate::ConnectOptions) is the same configuration as a builder, and can start from a URL:

```rust,no_run
use std::time::Duration;
use elephant::{ConnectOptions, Database, PoolOptions, SslMode};

# async fn example() -> Result<(), Box<dyn std::error::Error>> {
let options: ConnectOptions = std::env::var("DATABASE_URL")?.parse()?;
let options = options
    .application_name("billing-api")
    .connect_timeout(Duration::from_secs(5))
    .statement_timeout(Duration::from_secs(30))
    .session_parameter("timezone", "UTC")
    .ssl_mode(SslMode::VerifyFull);

let db = Database::connect_with(PoolOptions::new(), options).await?;
# Ok(()) }
```

`ConnectOptions` prints as a URL **without the password** (`postgres://app@db:5432/app`), so it is safe to log.

## The pool

[`Database`](crate::Database) is a pool of connections. Configure it with [`PoolOptions`](crate::PoolOptions):

```rust,no_run
use std::time::Duration;
use elephant::{Database, PoolOptions};

# async fn example() -> Result<(), elephant::Error> {
let db = Database::connect(
    PoolOptions::new()
        .min_connections(2)                                // kept open
        .max_connections(20)                               // never more
        .acquire_timeout(Duration::from_secs(5))           // waiting for a free one
        .idle_timeout(Some(Duration::from_secs(600)))      // close idle ones
        .max_lifetime(Some(Duration::from_secs(1800))),    // recycle old ones
    "postgres://app:secret@localhost:5432/app",
)
.await?;
# Ok(()) }
```

- Defaults: `min_connections` 0, `max_connections` 10, `acquire_timeout` 30 s, `idle_timeout` 10 min, `max_lifetime` 30 min.
- `Database::connect` opens the `min_connections` connections before returning. With a minimum of at least 1, a wrong URL or password fails at startup instead of at the first request.
- A connection whose query was interrupted (a timeout, a dropped future) is reset or discarded before the next user gets it, so no transaction or half-read result leaks between requests.
- `db.close().await` closes every connection, for a clean shutdown.

## TLS

Turn on the `tls` feature (rustls, with the Mozilla root certificates) and choose a mode:

```text
postgres://app@db.example.com/app?sslmode=verify-full
postgres://app@db.internal/app?sslmode=verify-full&sslrootcert=/etc/ssl/company-ca.pem
postgres://app@db.internal/app?sslmode=verify-full&sslcert=client.crt&sslkey=client.key
```

| `sslmode` | Encrypts | Checks the certificate | Checks the host name |
|---|---|---|---|
| `disable` | no | - | - |
| `prefer` | if the server offers it | no | no |
| `require` | yes | no | no |
| `verify-ca` | yes | yes | no |
| `verify-full` | yes | yes | yes |

Use `verify-full` in production. Without the `tls` feature, a mode that requires TLS is a connection error that tells you to enable it.

## Timeouts and cancellation

- `connect_timeout` limits establishing a connection; `acquire_timeout` limits waiting for one from the pool.
- `statement_timeout` limits each statement. When it expires, Elephant asks the server to cancel the statement and returns [`ConnectionError::StatementTimeout`](crate::ConnectionError::StatementTimeout).
- Any query can be stopped with a [`CancelToken`](crate::CancelToken), from another task (spawning tasks and timers is Tokio's API, so this example uses `tokio` as a dependency):

```rust,no_run
# use elephant::{Connection, Elephant};
# async fn example(conn: &mut Connection) -> Result<(), elephant::Error> {
if let Some(token) = conn.cancel_token() {
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_secs(10)).await;
        let _ = token.cancel().await;
    });
}
// Fails with SQLSTATE 57014 (query_canceled) if still running after 10 s.
let result = Elephant::new().raw("SELECT pg_sleep(60)").execute(&mut *conn).await;
# Ok(()) }
```

Dropping a query future (for example with `tokio::time::timeout`) is safe too: the connection is cleaned up before it is used again.

## `LISTEN` / `NOTIFY`

Notifications arrive on a dedicated connection:

```rust,no_run
# use elephant::Connection;
# async fn example() -> Result<(), elephant::Error> {
let mut listener = Connection::connect("postgres://app@localhost/app").await?;
listener.listen("orders").await?;

loop {
    let notification = listener.next_notification().await?;
    println!("{}: {}", notification.channel(), notification.payload());
}
# }
```

`conn.notify(channel, payload)` sends one; inside a transaction it is delivered at commit.

## `COPY`

`COPY` loads or exports rows much faster than `INSERT`/`SELECT`. Build the statement with the query builder and stream the data:

```rust,no_run
# use elephant::{Connection, Elephant, Table};
# #[derive(Table)] #[table(name = "measurements")] pub struct Measurement { pub sensor: i32, pub value: f64 }
# async fn example(conn: &mut Connection) -> Result<(), elephant::Error> {
let sql = Elephant::new();

// Import: COPY "measurements" ("sensor", "value") FROM STDIN (FORMAT csv)
let copy = sql
    .copy_from_stdin(Measurement::table())
    .columns((&Measurement::sensor, &Measurement::value))
    .csv()
    .to_sql()?;
let mut writer = conn.copy_in(&copy).await?;
writer.send(b"1,20.5\n2,21.0\n").await?;
let rows: u64 = writer.finish().await?;

// Export to any AsyncWrite: a file, a socket, an HTTP body
let export = sql.copy_to_stdout(Measurement::table()).csv().header().to_sql()?;
let mut csv: Vec<u8> = Vec::new();
conn.copy_out(&export).await?.write_to(&mut csv).await?;
# Ok(()) }
```

`writer.send_from(reader)` streams from any `AsyncRead`, and `writer.abort(reason)` cancels the import. `COPY` takes no parameters: the data is the stream.

## Observability

With the `tracing` feature, Elephant emits spans you can export to logs or OpenTelemetry:

| Span | Covers |
|---|---|
| `elephant.acquire` | waiting for a pool connection |
| `elephant.query` | a statement, with its SQL (never the parameter values) |
| `elephant.decode` | decoding the rows |

Parameters are never logged, so personal data and secrets in values stay out of your logs.
