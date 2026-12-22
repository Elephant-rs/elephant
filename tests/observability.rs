//! The `tracing` instrumentation records spans at layer boundaries and
//! never records parameter values.
//!
//! Run with `cargo test --features tracing -- --ignored` against the test
//! database (see `scripts/test-postgres.sh`).

use std::fmt::Debug;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use elephant::{Connection, Database, Elephant, PoolOptions};
use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::{Event, Metadata, Subscriber};

/// Records every span name, event message and field value it sees.
#[derive(Clone, Default)]
struct Recorder {
    lines: Arc<Mutex<Vec<String>>>,
    next_id: Arc<AtomicU64>,
}

struct Line(String);

impl Visit for Line {
    fn record_debug(&mut self, field: &Field, value: &dyn Debug) {
        self.0.push_str(&format!(" {}={value:?}", field.name()));
    }
}

impl Recorder {
    fn push(&self, line: Line) {
        self.lines.lock().unwrap().push(line.0);
    }

    fn lines(&self) -> Vec<String> {
        self.lines.lock().unwrap().clone()
    }
}

impl Subscriber for Recorder {
    fn enabled(&self, _: &Metadata<'_>) -> bool {
        true
    }

    fn new_span(&self, attributes: &Attributes<'_>) -> Id {
        let mut line = Line(format!("span {}", attributes.metadata().name()));
        attributes.record(&mut line);
        self.push(line);
        Id::from_u64(self.next_id.fetch_add(1, Ordering::Relaxed) + 1)
    }

    fn record(&self, _: &Id, values: &Record<'_>) {
        let mut line = Line("record".to_owned());
        values.record(&mut line);
        self.push(line);
    }

    fn record_follows_from(&self, _: &Id, _: &Id) {}

    fn event(&self, event: &Event<'_>) {
        let mut line = Line(format!("event {}", event.metadata().level()));
        event.record(&mut line);
        self.push(line);
    }

    fn enter(&self, _: &Id) {}

    fn exit(&self, _: &Id) {}
}

#[test]
#[ignore = "requires PostgreSQL"]
fn spans_cover_each_boundary_and_omit_parameter_values() {
    let url = std::env::var("ELEPHANT_TEST_DATABASE_URL")
        .expect("set ELEPHANT_TEST_DATABASE_URL to run PostgreSQL tests");
    let recorder = Recorder::default();
    let _guard = tracing::subscriber::set_default(recorder.clone());
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();

    let secret = "s3cr3t-parameter-value";
    runtime.block_on(async {
        let database = Database::connect(PoolOptions::new(), &url).await.unwrap();
        let echoed: String = Elephant::new()
            .raw("SELECT $1::text")
            .bind(secret)
            .one_as(&database)
            .await
            .unwrap();
        assert_eq!(echoed, secret);

        let mut connection = Connection::connect(&url).await.unwrap();
        connection
            .execute(
                &Elephant::new()
                    .raw("DO $$ BEGIN RAISE WARNING 'observed warning'; END $$")
                    .to_sql(),
            )
            .await
            .unwrap();
    });

    let lines = recorder.lines();
    let has = |needle: &str| lines.iter().any(|line| line.contains(needle));
    assert!(has("span elephant.acquire"), "{lines:#?}");
    assert!(
        has(r#"span elephant.query sql="SELECT $1::text""#),
        "{lines:#?}"
    );
    assert!(has("span elephant.decode rows=1"), "{lines:#?}");
    assert!(has("elephant.protocol.send"), "{lines:#?}");
    assert!(has("elephant.protocol.receive"), "{lines:#?}");
    assert!(has("event WARN") && has("observed warning"), "{lines:#?}");
    assert!(!has(secret), "a parameter value was recorded: {lines:#?}");
}
