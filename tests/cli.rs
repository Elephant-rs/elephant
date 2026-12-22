//! The `elephant` binary, end to end. The ignored tests need PostgreSQL
//! (see `scripts/test-postgres.sh`).

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

struct Run {
    code: i32,
    stdout: String,
    stderr: String,
}

fn scratch(name: &str) -> PathBuf {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("m10")
        .join(name);
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).unwrap();
    path
}

fn database_url() -> String {
    std::env::var("ELEPHANT_TEST_DATABASE_URL")
        .expect("set ELEPHANT_TEST_DATABASE_URL to run PostgreSQL tests")
}

fn command(directory: &Path, arguments: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_elephant"));
    command
        .args(arguments)
        .current_dir(directory)
        .env_remove("DATABASE_URL")
        .env("NO_COLOR", "1");
    command
}

fn finish(output: Output) -> Run {
    Run {
        code: output.status.code().unwrap_or(-1),
        stdout: String::from_utf8(output.stdout).unwrap(),
        stderr: String::from_utf8(output.stderr).unwrap(),
    }
}

fn elephant(directory: &Path, arguments: &[&str], stdin: &str) -> Run {
    let mut child = command(directory, arguments)
        .env(
            "DATABASE_URL",
            std::env::var("ELEPHANT_TEST_DATABASE_URL").unwrap_or_default(),
        )
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(stdin.as_bytes())
        .unwrap();
    let run = finish(child.wait_with_output().unwrap());
    if let Some(secret) = password_in_url() {
        assert!(
            !run.stdout.contains(&secret) && !run.stderr.contains(&secret),
            "the password was printed:\n{}\n{}",
            run.stdout,
            run.stderr
        );
    }
    run
}

/// `:password@` of the test URL: the password can equal the user or
/// database name, which may be shown.
fn password_in_url() -> Option<String> {
    let url = std::env::var("ELEPHANT_TEST_DATABASE_URL").ok()?;
    let credentials = url.split_once("://")?.1.split_once('@')?.0;
    let password = credentials.split_once(':')?.1;
    Some(format!(":{password}@"))
}

/// Runs one statement through the console. Each call gets its own
/// directory: tests run in parallel, and `scratch` empties the directory.
fn sql(statement: &str) {
    static CALLS: AtomicUsize = AtomicUsize::new(0);
    let directory = scratch(&format!("sql-{}", CALLS.fetch_add(1, Ordering::Relaxed)));
    let run = elephant(&directory, &["console"], &format!("{statement};\n"));
    assert_eq!(run.code, 0, "{statement}: {}", run.stderr);
}

#[test]
fn help_version_and_usage_errors() {
    let directory = scratch("usage");
    let help = finish(command(&directory, &["--help"]).output().unwrap());
    assert_eq!(help.code, 0);
    assert!(
        help.stdout
            .starts_with("Usage: elephant [options] <command>")
    );
    let version = finish(command(&directory, &["--version"]).output().unwrap());
    assert_eq!(
        version.stdout,
        format!("elephant {}\n", env!("CARGO_PKG_VERSION"))
    );
    let unknown = finish(command(&directory, &["migrate", "up"]).output().unwrap());
    assert_eq!(unknown.code, 2);
    assert!(
        unknown
            .stderr
            .starts_with("error: unknown command `migrate up`")
    );
}

#[test]
fn configuration_errors_fail_without_showing_secrets() {
    let directory = scratch("configuration");
    let missing = finish(
        command(&directory, &["migrate", "status"])
            .output()
            .unwrap(),
    );
    assert_eq!(missing.code, 1);
    assert_eq!(
        missing.stderr,
        "error: no database URL: pass --database-url, set DATABASE_URL or add database_url to elephant.toml\n"
    );

    fs::write(
        directory.join("elephant.toml"),
        "database_url = postgres://u:s3cret@h/db\n",
    )
    .unwrap();
    let invalid = finish(
        command(&directory, &["migrate", "status"])
            .output()
            .unwrap(),
    );
    assert_eq!(invalid.code, 1);
    assert_eq!(
        invalid.stderr,
        "error: elephant.toml:1: expected key = \"value\"\n"
    );

    // Nothing listens on port 1: the connection fails, and neither the URL
    // nor its password appears.
    fs::remove_file(directory.join("elephant.toml")).unwrap();
    let refused = finish(
        command(
            &directory,
            &[
                "migrate",
                "status",
                "--database-url",
                "postgres://u:s3cret@127.0.0.1:1/db?connect_timeout=2",
            ],
        )
        .output()
        .unwrap(),
    );
    assert_eq!(refused.code, 1);
    assert!(!refused.stderr.contains("s3cret"), "{}", refused.stderr);
    let malformed = finish(
        command(
            &directory,
            &["console", "--database-url", "mysql://u:s3cret@h/db"],
        )
        .output()
        .unwrap(),
    );
    assert_eq!(malformed.code, 1);
    assert!(
        malformed
            .stderr
            .starts_with("error: invalid connection URL"),
        "{}",
        malformed.stderr
    );
    assert!(!malformed.stderr.contains("s3cret"));
}

#[test]
fn migrate_new_creates_an_empty_migration() {
    let directory = scratch("new");
    let run = finish(
        command(
            &directory,
            &["migrate", "new", "create_things", "--migrations", "db"],
        )
        .output()
        .unwrap(),
    );
    assert_eq!(run.code, 0, "{}", run.stderr);
    let created: Vec<PathBuf> = fs::read_dir(directory.join("db"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    assert_eq!(created.len(), 1);
    let name = created[0].file_name().unwrap().to_str().unwrap().to_owned();
    assert!(
        name.ends_with("_create_things") && name.len() == "_create_things".len() + 14,
        "{name}"
    );
    assert_eq!(
        fs::read_to_string(created[0].join("up.sql")).unwrap(),
        "-- Write the migration here.\n"
    );
    assert!(created[0].join("down.sql").is_file());
    assert_eq!(
        run.stdout,
        format!("Created {}\n", Path::new("db").join(&name).display())
    );
}

#[test]
#[ignore = "requires PostgreSQL"]
fn migrations_apply_list_and_revert() {
    let directory = scratch("migrate");
    sql("DROP TABLE IF EXISTS m10_cli_things, m10_cli_migrations CASCADE");
    fs::write(
        directory.join("elephant.toml"),
        "migrations = \"db/migrations\"\nmigrations_table = \"m10_cli_migrations\"\n",
    )
    .unwrap();
    let migrations = directory.join("db/migrations");
    let write = |id: &str, up: &str, down: Option<&str>| {
        let path = migrations.join(id);
        fs::create_dir_all(&path).unwrap();
        fs::write(path.join("up.sql"), up).unwrap();
        if let Some(down) = down {
            fs::write(path.join("down.sql"), down).unwrap();
        }
    };
    write(
        "1_create_things",
        "CREATE TABLE m10_cli_things (id int);",
        Some("DROP TABLE m10_cli_things;"),
    );
    write(
        "2_add_name",
        "ALTER TABLE m10_cli_things ADD COLUMN name text;",
        Some("ALTER TABLE m10_cli_things DROP COLUMN name;"),
    );

    let status = elephant(&directory, &["migrate", "status"], "");
    assert_eq!(status.code, 0, "{}", status.stderr);
    assert!(
        status
            .stdout
            .contains(" 1       | create_things | pending |"),
        "{}",
        status.stdout
    );

    let applied = elephant(&directory, &["migrate"], "");
    assert_eq!(applied.code, 0, "{}", applied.stderr);
    let lines: Vec<&str> = applied.stdout.lines().collect();
    assert!(
        lines[0].starts_with("Applied 1_create_things ("),
        "{}",
        applied.stdout
    );
    assert!(lines[1].starts_with("Applied 2_add_name ("));
    assert_eq!(
        elephant(&directory, &["migrate"], "").stdout,
        "No pending migrations.\n"
    );

    let json = elephant(&directory, &["migrate", "status", "--format", "json"], "");
    assert!(json.stdout.starts_with("[\n  {\"version\": \"1\", \"name\": \"create_things\", \"state\": \"applied\", \"applied_at\": \"20"), "{}", json.stdout);

    let declined = elephant(&directory, &["migrate", "revert"], "n\n");
    assert_eq!(declined.code, 1);
    assert!(declined.stderr.contains("Revert 2_add_name? [y/N]"));
    assert!(declined.stderr.contains("error: revert cancelled"));

    let reverted = elephant(&directory, &["migrate", "revert", "2", "--yes"], "");
    assert_eq!(reverted.code, 0, "{}", reverted.stderr);
    assert!(reverted.stdout.starts_with("Reverted 2_add_name ("));
    assert!(reverted.stdout.contains("\nReverted 1_create_things ("));

    write("3_broken", "SELECT 1 / 0;", None);
    let failed = elephant(&directory, &["migrate"], "");
    assert_eq!(failed.code, 1);
    assert!(
        failed
            .stderr
            .contains("error: 3_broken/up.sql failed: ERROR: division by zero (SQLSTATE 22012)"),
        "{}",
        failed.stderr
    );
    sql("DROP TABLE IF EXISTS m10_cli_things, m10_cli_migrations CASCADE");
}

#[test]
#[ignore = "requires PostgreSQL"]
fn the_declared_schema_drives_diff_and_generate() {
    use elephant::Table;
    use elephant::introspection::{DatabaseSchema, TableDefinition};

    #[derive(Table)]
    #[table(schema = "m10_declared", name = "notes")]
    #[allow(dead_code)]
    struct Note {
        #[column(primary_key, identity)]
        id: i64,
        body: String,
        archived: Option<bool>,
    }

    let directory = scratch("declared");
    sql("DROP SCHEMA IF EXISTS m10_declared CASCADE");
    sql("CREATE SCHEMA m10_declared");
    sql("DROP TABLE IF EXISTS m10_declared_migrations");
    fs::write(
        directory.join("elephant.toml"),
        "declared_schema = \"schema.json\"\nschemas = \"m10_declared\"\n\
         migrations_table = \"m10_declared_migrations\"\n",
    )
    .unwrap();
    let declared = DatabaseSchema::declared([TableDefinition::declared::<Note>()]);
    fs::write(directory.join("schema.json"), declared.to_json()).unwrap();

    let diff = elephant(&directory, &["schema", "diff"], "");
    assert_eq!(diff.code, 0, "{}", diff.stderr);
    assert!(
        diff.stdout
            .starts_with("CREATE TABLE \"m10_declared\".\"notes\" ("),
        "{}",
        diff.stdout
    );

    let generated = elephant(&directory, &["migrate", "generate", "create_notes"], "");
    assert_eq!(generated.code, 0, "{}", generated.stderr);
    assert!(generated.stdout.starts_with("Created migrations"));
    let applied = elephant(&directory, &["migrate"], "");
    assert!(
        applied.stdout.contains("_create_notes ("),
        "{}",
        applied.stdout
    );
    let diff = elephant(&directory, &["schema", "diff"], "");
    assert_eq!(diff.stdout, "The database matches the declared schema.\n");

    // A dropped column is marked as destructive.
    sql("ALTER TABLE m10_declared.notes ADD COLUMN legacy text");
    let diff = elephant(&directory, &["schema", "diff", "--format", "json"], "");
    assert_eq!(
        diff.stdout,
        "[{\"sql\": \"ALTER TABLE \\\"m10_declared\\\".\\\"notes\\\" DROP COLUMN \\\"legacy\\\"\", \"destructive\": true, \"error\": null}]\n"
    );
    let text = elephant(&directory, &["schema", "diff"], "");
    assert!(text.stdout.starts_with("-- DESTRUCTIVE"), "{}", text.stdout);
    sql("DROP SCHEMA m10_declared CASCADE");
    sql("DROP TABLE IF EXISTS m10_declared_migrations");
}

const PULL_SCHEMA: &str = "
DROP SCHEMA IF EXISTS m10_pull CASCADE;
CREATE SCHEMA m10_pull;
CREATE TYPE m10_pull.status AS ENUM ('draft', 'in review', 'published');
CREATE TABLE m10_pull.accounts (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    email varchar(255) NOT NULL UNIQUE,
    nickname text,
    status m10_pull.status NOT NULL DEFAULT 'draft',
    created_at timestamptz NOT NULL DEFAULT now(),
    balance numeric(12, 2) NOT NULL DEFAULT 0 CHECK (balance >= 0),
    external_id uuid,
    settings jsonb,
    tags text[],
    type text,
    \"Display Name\" text,
    location point,
    doubled bigint GENERATED ALWAYS AS (id * 2) STORED
);
CREATE TABLE m10_pull.entries (
    account_id bigint NOT NULL REFERENCES m10_pull.accounts (id) ON DELETE CASCADE,
    position integer NOT NULL,
    amount double precision NOT NULL,
    recorded date,
    PRIMARY KEY (account_id, position)
);
CREATE INDEX entries_recorded ON m10_pull.entries (recorded);
";

fn snapshot(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/snapshots")
        .join(name)
}

#[test]
#[ignore = "requires PostgreSQL"]
fn schema_pull_matches_the_compiled_snapshot() {
    let directory = scratch("pull");
    let setup = elephant(&directory, &["console"], PULL_SCHEMA);
    assert_eq!(setup.code, 0, "{}", setup.stderr);

    let pulled = elephant(
        &directory,
        &[
            "schema",
            "pull",
            "--schema",
            "m10_pull",
            "--output",
            "src/schema",
        ],
        "",
    );
    assert_eq!(pulled.code, 0, "{}", pulled.stderr);
    assert_eq!(
        pulled.stdout,
        format!("Wrote {}\n", Path::new("src/schema/m10_pull.rs").display())
    );
    let generated = fs::read_to_string(directory.join("src/schema/m10_pull.rs")).unwrap();
    let model = elephant(
        &directory,
        &["schema", "pull", "--schema", "m10_pull", "--format", "json"],
        "",
    );
    assert_eq!(model.code, 0, "{}", model.stderr);
    if std::env::var_os("ELEPHANT_UPDATE_SNAPSHOTS").is_some() {
        fs::write(snapshot("m10_pull.rs"), &generated).unwrap();
        fs::write(snapshot("m10_pull.json"), &model.stdout).unwrap();
    }
    // tests/generated.rs compiles the code snapshot, and the codegen unit
    // test generates it from the model snapshot.
    assert_eq!(
        generated,
        fs::read_to_string(snapshot("m10_pull.rs")).unwrap()
    );
    assert_eq!(
        model.stdout,
        fs::read_to_string(snapshot("m10_pull.json")).unwrap()
    );

    let stdout = elephant(&directory, &["schema", "pull", "--schema", "m10_pull"], "");
    assert_eq!(stdout.stdout, generated);
    elephant(&directory, &["console"], "DROP SCHEMA m10_pull CASCADE;\n");
}

#[test]
#[ignore = "requires PostgreSQL"]
fn a_console_session_from_standard_input() {
    let directory = scratch("console");
    let script = "\
DROP TABLE IF EXISTS m10_console_items;
CREATE TABLE m10_console_items (
    id int PRIMARY KEY,
    label text NOT NULL DEFAULT '', -- a comment; with a semicolon
    note text
);
INSERT INTO m10_console_items VALUES (1, '', NULL), (2, 'a;b', 'x');
SELECT * FROM m10_console_items ORDER BY id;
.tables
.describe m10_console_items
.indexes m10_console_items
.schema m10_console_items
SELECT 1 +
  'oops'::int;
.timing on
SELECT n FROM generate_series(1, 5000) AS n;
.timing off
.explain SELECT * FROM m10_console_items
.explain_analyze DELETE FROM m10_console_items
n
.nothing
DROP TABLE m10_console_items;
.help
.quit
SELECT 'never run';
";
    let run = elephant(&directory, &["console"], script);
    assert_eq!(run.code, 1, "two statements failed:\n{}", run.stderr);
    let out = &run.stdout;
    assert!(
        out.starts_with(&format!(
            "Elephant {}\nDatabase: postgres://",
            env!("CARGO_PKG_VERSION")
        )),
        "{out}"
    );
    assert!(out.contains("\nPostgreSQL 1"), "{out}");
    assert!(out.contains("CREATE TABLE\nINSERT 0 2\n"), "{out}");
    assert!(out.contains(
        " id | label | note\n----+-------+------\n 1  |       | NULL\n 2  | a;b   | x\n(2 rows)\n"
    ), "{out}");
    assert!(
        out.lines()
            .any(|line| line.starts_with(" public | m10_console_items ") && line.ends_with("| 3")),
        "{out}"
    );
    assert!(out.contains("Table public.m10_console_items\n"), "{out}");
    assert!(
        out.contains(" label  | text    | no       | ''::text"),
        "{out}"
    );
    assert!(
        out.contains("Primary key: m10_console_items_pkey (id)\n"),
        "{out}"
    );
    assert!(
        out.contains(
            "CREATE TABLE \"public\".\"m10_console_items\" (\n    \"id\" integer NOT NULL,"
        ),
        "{out}"
    );
    assert!(out.contains("(1000 rows)\nTime: "), "{out}");
    assert!(
        out.contains("\nSeq Scan on m10_console_items  (cost="),
        "{out}"
    );
    assert!(out.contains("Not run.\n"), "{out}");
    assert!(
        out.contains("DROP TABLE\nSQL statements end with ;"),
        "{out}"
    );
    assert!(out.ends_with("leave (or end the input)\n\nCtrl-C cancels the running statement, or clears the statement being typed.\n"), "{out}");
    assert!(!out.contains("never run"));

    let err = &run.stderr;
    assert!(err.contains(
        "ERROR: invalid input syntax for type integer: \"oops\" (SQLSTATE 22P02)\nLINE 2:   'oops'::int\n          ^\n"
    ), "{err}");
    assert!(
        err.contains("note: only the first 1000 rows were fetched"),
        "{err}"
    );
    assert!(
        err.contains("EXPLAIN ANALYZE runs the statement. Run it? [y/N]"),
        "{err}"
    );
    assert!(
        err.contains("error: unknown command .nothing; try .help"),
        "{err}"
    );
    assert!(err.ends_with("error: 2 statements failed\n"), "{err}");
}

#[cfg(unix)]
#[test]
#[ignore = "requires PostgreSQL"]
fn ctrl_c_cancels_the_running_statement_and_keeps_the_console() {
    let directory = scratch("cancel");
    let mut child = command(&directory, &["console"])
        .env("DATABASE_URL", database_url())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    stdin.write_all(b"SELECT pg_sleep(30);\n").unwrap();
    std::thread::sleep(Duration::from_secs(2));
    let status = Command::new("kill")
        .args(["-INT", &child.id().to_string()])
        .status()
        .unwrap();
    assert!(status.success());
    stdin.write_all(b"SELECT 'still here' AS state;\n").unwrap();
    drop(stdin);
    let run = finish(child.wait_with_output().unwrap());
    assert!(
        run.stderr
            .contains("canceling statement due to user request (SQLSTATE 57014)"),
        "{}",
        run.stderr
    );
    assert!(
        run.stdout.contains(" still here\n(1 row)\n"),
        "{}",
        run.stdout
    );
}
