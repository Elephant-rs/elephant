# Migrations

Turn on the `migrate` feature for versioned SQL migrations, and `cli` for the `elephant` command that manages them.

## Layout

A migration is a directory named `<version>_<name>`, with an `up.sql` and an optional `down.sql`:

```text
migrations/
├── 20260105093000_create_users/
│   ├── up.sql
│   └── down.sql
└── 20260112150000_index_users_email/
    └── up.sql
```

- The version (any integer; a timestamp by convention) orders the migrations.
- Each script runs in its own transaction: a failing migration leaves nothing behind.
- A script whose first line is `-- elephant:no-transaction` runs outside a transaction, one statement at a time, for statements PostgreSQL refuses inside one (`CREATE INDEX CONCURRENTLY`).
- Without `down.sql`, a migration cannot be reverted.
- Applied migrations are recorded in the `elephant_migrations` table with a SHA-256 checksum. Editing an applied `up.sql` is detected and refused.
- A PostgreSQL advisory lock serializes runs, so several instances of your service can start at once, also when a migration runs `CREATE INDEX CONCURRENTLY`: a waiting instance retries the lock every 100 ms instead of blocking inside a statement, which the index build would wait for. A run waits for as long as the other one takes; `Migrator::new(..).lock_timeout(Duration::from_secs(60))` makes it give up with `MigrationError::LockTimeout` instead. The lock is released when the session holding it ends, even if its process dies.

## From the command line

```bash
cargo install elephant --features cli
export DATABASE_URL=postgres://app:secret@localhost:5432/app

elephant migrate new create_users   # migrations/<now>_create_users/{up,down}.sql
elephant migrate                    # apply every pending migration
elephant migrate status             # applied, pending, changed, missing
elephant migrate revert             # revert the last one (asks first; --yes skips)
elephant migrate revert 3 --yes     # revert the last three
```

Configuration comes from `--database-url`, then `DATABASE_URL`, then an `elephant.toml` in the current directory:

```toml
database_url = "postgres://app:secret@localhost:5432/app"
migrations = "db/migrations"             # default: migrations
migrations_table = "schema_history"      # default: elephant_migrations
declared_schema = "schema.json"          # for schema diff and migrate generate
schemas = "public, billing"              # default: public
```

`elephant --help` lists every command and option. The password is never printed.

## From your application

Run pending migrations at startup, from files:

```rust,no_run
use elephant::Database;
use elephant::migration::{Migrations, Migrator};

# async fn example(db: &Database) -> Result<(), Box<dyn std::error::Error>> {
let migrator = Migrator::new(Migrations::from_directory("migrations")?);
let mut conn = db.acquire().await?;
let report = migrator.run(&mut conn).await?;
for ran in &report.applied {
    println!("applied {} {} in {:?}", ran.version, ran.name, ran.duration);
}
# Ok(()) }
```

Or embed them in the binary, so the deployed program needs no files. `embed_migrations!` reads the directory, relative to your `Cargo.toml`, at compile time:

```rust,ignore
use elephant::migration::{Migrator, embed_migrations};

let migrator = Migrator::new(embed_migrations!("migrations"));
migrator.run(&mut conn).await?;
```

`migrator.status(&mut conn)` lists applied, pending, changed and missing migrations without changing anything, and `migrator.revert(&mut conn, n)` reverts the last `n`.

## Generating migrations from your structs

Elephant can compare your `#[derive(Table)]` structs with the database and write the migration for the difference. It writes files for you to review; it never changes the database on its own.

1. Export the declared schema from your code, for example in a test (feature `introspection`, which `migrate` includes):

```rust,no_run
use elephant::Table;
use elephant::introspection::{DatabaseSchema, TableDefinition};

#[derive(Table)]
#[table(name = "users")]
pub struct User {
    #[column(primary_key, identity)]
    pub id: i64,
    #[column(unique)]
    pub email: String,
    #[column(default = "true")]
    pub active: bool,
}

#[test]
fn export_schema() {
    let schema = DatabaseSchema::declared([TableDefinition::declared::<User>()]);
    std::fs::write("schema.json", schema.to_json()).unwrap();
}
```

2. Compare and generate:

```bash
elephant schema diff                   # the DDL; data-losing changes are marked -- DESTRUCTIVE
elephant migrate generate add_users    # writes migrations/<now>_add_users/{up,down}.sql
elephant migrate                       # apply it after reviewing
```

The CLI reads the JSON file and never compiles or runs your code. Objects your structs do not describe (other tables, views, functions) are never dropped. A change that loses data gets no automatic `down.sql`, only a comment explaining why.

The same steps exist in code: [`introspect`](crate::introspection::introspect) reads a schema from `pg_catalog`, [`diff`](crate::introspection::diff) compares two schemas, [`statements`](crate::introspection::statements) renders the DDL, and [`draft`](crate::migration::draft) / [`write_draft`](crate::migration::write_draft) write a migration.

## Starting from an existing database

`elephant schema pull` writes `#[derive(Table)]` structs and `#[derive(PgEnum)]` enums for the tables of a database:

```bash
elephant schema pull --output src/schema          # one <schema>.rs per schema
elephant schema pull --schema public --schema billing
```

The generated code compiles; review it before use. Columns without a Rust mapping and generated columns are left out with a comment, and multi-column constraints, checks and indexes are listed in comments.

## The console

`elephant console` opens an SQL console on the database:

```text
elephant> SELECT id, email FROM users LIMIT 3;
elephant> .tables
elephant> .describe users
elephant> .indexes users
elephant> .schema users
elephant> .explain SELECT * FROM users WHERE email = 'a@b.c'
elephant> .timing on
elephant> .quit
```

Results show at most 1000 rows. `Ctrl-C` cancels the running statement and keeps the console open. A script can be piped in: `elephant console < script.sql` exits with 1 if a statement failed.
