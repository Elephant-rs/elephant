//! Schema model, diff and DDL. The offline tests need no database; the
//! ignored ones read and change a real schema (see
//! `scripts/test-postgres.sh`).

use elephant::introspection::{
    Change, CheckConstraint, ColumnDefault, ColumnDefinition, Coverage, DatabaseSchema, DdlError,
    EnumDefinition, ExtensionDefinition, ForeignKeyDefinition, GeneratedColumn, Identity,
    IndexDefinition, IndexKey, PrimaryKey, QualifiedName, ReferentialAction, SequenceDefinition,
    TableDefinition, UniqueConstraint, diff, introspect, statements,
};
use elephant::{Connection, Elephant, Table};

#[derive(Table)]
#[table(schema = "shop", name = "customers")]
#[allow(dead_code)]
struct Customer {
    #[column(primary_key, identity)]
    id: i64,
    #[column(unique)]
    email: String,
    nickname: Option<String>,
    #[column(default = "'active'::text")]
    status: String,
    #[column(default)]
    score: i32,
}

#[derive(Table)]
#[table(schema = "shop", name = "orders")]
#[allow(dead_code)]
struct Order {
    #[column(primary_key, identity)]
    id: i64,
    #[column(references = "shop.customers.id")]
    customer_id: i64,
    total: f64,
    tags: Vec<String>,
}

fn name(table: &str) -> QualifiedName {
    QualifiedName::new("shop", table)
}

fn column(name: &str, data_type: &str, nullable: bool) -> ColumnDefinition {
    ColumnDefinition::new(name, data_type, nullable)
}

/// A complete model with one table, as introspection would return it.
fn database(tables: Vec<TableDefinition>) -> DatabaseSchema {
    DatabaseSchema {
        tables,
        ..DatabaseSchema::empty(Coverage::COMPLETE)
    }
}

fn users() -> TableDefinition {
    let mut table = TableDefinition::new(name("users"));
    let mut id = column("id", "bigint", false);
    id.identity = Some(Identity::ByDefault);
    table.columns = vec![id, column("email", "text", false)];
    table.primary_key = Some(PrimaryKey {
        name: Some("users_pkey".to_owned()),
        columns: vec!["id".to_owned()],
    });
    table
}

fn posts() -> TableDefinition {
    let mut table = TableDefinition::new(name("posts"));
    table.columns = vec![
        column("id", "bigint", false),
        column("user_id", "bigint", false),
    ];
    table.foreign_keys = vec![ForeignKeyDefinition {
        name: Some("posts_user_id_fkey".to_owned()),
        columns: vec!["user_id".to_owned()],
        references: name("users"),
        referenced_columns: vec!["id".to_owned()],
        on_delete: ReferentialAction::Cascade,
        on_update: ReferentialAction::NoAction,
    }];
    table.indexes = vec![IndexDefinition {
        name: "posts_user_id_idx".to_owned(),
        keys: vec![IndexKey::Column("user_id".to_owned())],
        unique: false,
        method: "btree".to_owned(),
        predicate: None,
    }];
    table
}

fn sql(changes: &[Change]) -> Vec<String> {
    statements(changes).expect("every change has DDL")
}

#[test]
fn derive_table_produces_the_schema_model() {
    let customers = TableDefinition::declared::<Customer>();
    assert_eq!(customers.name, name("customers"));
    let mut id = column("id", "bigint", false);
    id.identity = Some(Identity::ByDefault);
    let mut status = column("status", "text", false);
    status.default = Some(ColumnDefault::Sql("'active'::text".to_owned()));
    let mut score = column("score", "integer", false);
    score.default = Some(ColumnDefault::Unspecified);
    assert_eq!(
        customers.columns,
        [
            id,
            column("email", "text", false),
            column("nickname", "text", true),
            status,
            score,
        ]
    );
    assert_eq!(
        customers.primary_key,
        Some(PrimaryKey {
            name: None,
            columns: vec!["id".to_owned()],
        })
    );
    assert_eq!(
        customers.unique_constraints,
        [UniqueConstraint {
            name: None,
            columns: vec!["email".to_owned()],
        }]
    );

    let orders = TableDefinition::declared::<Order>();
    assert_eq!(
        orders.column("total").map(|c| c.data_type.as_str()),
        Some("double precision")
    );
    assert_eq!(
        orders.column("tags").map(|c| c.data_type.as_str()),
        Some("text[]")
    );
    assert_eq!(
        orders.foreign_keys,
        [ForeignKeyDefinition {
            name: None,
            columns: vec!["customer_id".to_owned()],
            references: name("customers"),
            referenced_columns: vec!["id".to_owned()],
            on_delete: ReferentialAction::NoAction,
            on_update: ReferentialAction::NoAction,
        }]
    );

    let declared = DatabaseSchema::declared([
        TableDefinition::declared::<Order>(),
        TableDefinition::declared::<Customer>(),
    ]);
    let names: Vec<&str> = declared
        .tables
        .iter()
        .map(|t| t.name.name.as_str())
        .collect();
    assert_eq!(names, ["customers", "orders"]);
    assert_eq!(declared.coverage, Coverage::PARTIAL);
}

#[test]
fn identical_models_have_no_changes() {
    let schema = database(vec![posts(), users()]);
    assert_eq!(diff(&schema, &schema), []);
}

#[test]
fn a_new_table_is_created_before_its_indexes_and_foreign_keys() {
    let current = database(vec![users()]);
    let desired = database(vec![posts(), users()]);
    let changes = diff(&current, &desired);
    assert!(changes.iter().all(|change| !change.is_destructive()));
    assert_eq!(
        sql(&changes),
        [
            "CREATE TABLE \"shop\".\"posts\" (\n    \"id\" bigint NOT NULL,\n    \"user_id\" bigint NOT NULL\n)",
            "CREATE INDEX \"posts_user_id_idx\" ON \"shop\".\"posts\" USING btree (\"user_id\")",
            "ALTER TABLE \"shop\".\"posts\" ADD CONSTRAINT \"posts_user_id_fkey\" FOREIGN KEY (\"user_id\") REFERENCES \"shop\".\"users\" (\"id\") ON DELETE CASCADE",
        ]
    );
}

#[test]
fn dropping_tables_drops_foreign_keys_first_and_is_destructive() {
    let current = database(vec![posts(), users()]);
    let desired = database(vec![]);
    let changes = diff(&current, &desired);
    assert_eq!(
        sql(&changes),
        [
            "ALTER TABLE \"shop\".\"posts\" DROP CONSTRAINT \"posts_user_id_fkey\"",
            "DROP TABLE \"shop\".\"posts\"",
            "DROP TABLE \"shop\".\"users\"",
        ]
    );
    assert!(!changes[0].is_destructive());
    assert!(changes[1].is_destructive());
}

#[test]
fn column_changes_are_detected_and_marked() {
    let mut current = users();
    current.columns.push(column("age", "smallint", true));
    current
        .columns
        .push(column("code", "character varying(20)", true));
    current.columns.push(column("legacy", "text", true));
    let mut desired = users();
    desired.columns.push(column("age", "integer", false));
    desired
        .columns
        .push(column("code", "character varying(10)", true));
    let mut created = column("created", "timestamp with time zone", false);
    created.default = Some(ColumnDefault::Sql("now()".to_owned()));
    desired.columns.push(created);
    desired.columns.push(column("required", "text", false));

    let changes = diff(&database(vec![current]), &database(vec![desired]));
    let described: Vec<(String, bool)> = sql(&changes)
        .into_iter()
        .zip(changes.iter().map(Change::is_destructive))
        .collect();
    let table = "ALTER TABLE \"shop\".\"users\"";
    assert_eq!(
        described,
        [
            (format!("{table} DROP COLUMN \"legacy\""), true),
            (
                format!(
                    "{table} ADD COLUMN \"created\" timestamp with time zone DEFAULT now() NOT NULL"
                ),
                false
            ),
            (
                format!("{table} ADD COLUMN \"required\" text NOT NULL"),
                true
            ),
            (format!("{table} ALTER COLUMN \"age\" TYPE integer"), false),
            (
                format!("{table} ALTER COLUMN \"code\" TYPE character varying(10)"),
                true
            ),
            (format!("{table} ALTER COLUMN \"age\" SET NOT NULL"), true),
        ]
    );
}

#[test]
fn defaults_identity_and_generation_changes() {
    let mut current = users();
    let mut email = column("email", "text", false);
    email.default = Some(ColumnDefault::Sql("''::text".to_owned()));
    current.columns[1] = email;
    current.columns.push(column("total", "integer", false));
    current.columns.push(column("serial", "integer", false));
    let mut desired = users();
    desired.columns[0].identity = Some(Identity::Always);
    let mut total = column("total", "integer", false);
    total.generated = Some(GeneratedColumn {
        expression: "(id * 2)".to_owned(),
        stored: true,
    });
    desired.columns.push(total);
    let mut serial = column("serial", "integer", false);
    serial.identity = Some(Identity::ByDefault);
    desired.columns.push(serial);

    let changes = diff(&database(vec![current]), &database(vec![desired]));
    let table = "ALTER TABLE \"shop\".\"users\"";
    assert_eq!(
        sql(&changes),
        [
            format!("{table} DROP COLUMN \"total\""),
            format!(
                "{table} ADD COLUMN \"total\" integer GENERATED ALWAYS AS ((id * 2)) STORED NOT NULL"
            ),
            format!("{table} ALTER COLUMN \"email\" DROP DEFAULT"),
            format!("{table} ALTER COLUMN \"id\" SET GENERATED ALWAYS"),
            format!("{table} ALTER COLUMN \"serial\" ADD GENERATED BY DEFAULT AS IDENTITY"),
        ]
    );
}

#[test]
fn an_unspecified_default_matches_any_default() {
    let mut current = users();
    current.columns[1].default = Some(ColumnDefault::Sql("'x'::text".to_owned()));
    let mut desired = users();
    desired.columns[1].default = Some(ColumnDefault::Unspecified);
    assert_eq!(diff(&database(vec![current]), &database(vec![desired])), []);
}

#[test]
fn constraint_and_index_changes() {
    let mut current = posts();
    current.unique_constraints.push(UniqueConstraint {
        name: Some("posts_id_key".to_owned()),
        columns: vec!["id".to_owned()],
    });
    let mut desired = posts();
    desired.primary_key = Some(PrimaryKey {
        name: None,
        columns: vec!["id".to_owned()],
    });
    desired.foreign_keys[0].on_delete = ReferentialAction::Restrict;
    desired.check_constraints.push(CheckConstraint {
        name: Some("posts_id_check".to_owned()),
        expression: "(id > 0)".to_owned(),
    });
    desired.indexes[0].predicate = Some("(user_id IS NOT NULL)".to_owned());
    desired.indexes.push(IndexDefinition {
        name: "posts lower".to_owned(),
        keys: vec![IndexKey::Expression("lower((id)::text)".to_owned())],
        unique: true,
        method: "btree".to_owned(),
        predicate: None,
    });

    let changes = diff(
        &database(vec![current, users()]),
        &database(vec![desired, users()]),
    );
    let table = "ALTER TABLE \"shop\".\"posts\"";
    assert_eq!(
        sql(&changes),
        [
            format!("{table} DROP CONSTRAINT \"posts_user_id_fkey\""),
            "DROP INDEX \"shop\".\"posts_user_id_idx\"".to_owned(),
            format!("{table} DROP CONSTRAINT \"posts_id_key\""),
            format!("{table} ADD PRIMARY KEY (\"id\")"),
            format!("{table} ADD CONSTRAINT \"posts_id_check\" CHECK ((id > 0))"),
            "CREATE INDEX \"posts_user_id_idx\" ON \"shop\".\"posts\" USING btree (\"user_id\") WHERE (user_id IS NOT NULL)".to_owned(),
            "CREATE UNIQUE INDEX \"posts lower\" ON \"shop\".\"posts\" USING btree ((lower((id)::text)))".to_owned(),
            format!(
                "{table} ADD CONSTRAINT \"posts_user_id_fkey\" FOREIGN KEY (\"user_id\") REFERENCES \"shop\".\"users\" (\"id\") ON DELETE RESTRICT"
            ),
        ]
    );
}

#[test]
fn enums_sequences_and_extensions() {
    let status = |labels: &[&str]| EnumDefinition {
        name: name("status"),
        labels: labels.iter().map(|label| (*label).to_owned()).collect(),
    };
    let sequence = |increment| SequenceDefinition {
        name: name("tickets"),
        data_type: "bigint".to_owned(),
        start: 1,
        increment,
        min: 1,
        max: i64::MAX,
        cycle: false,
    };
    let mut current = database(vec![]);
    current.enums = vec![status(&["draft", "published"])];
    current.sequences = vec![sequence(1)];
    let mut desired = database(vec![]);
    desired.enums = vec![
        status(&["draft", "in 'review'", "published", "archived"]),
        EnumDefinition {
            name: name("mood"),
            labels: vec!["ok".to_owned()],
        },
    ];
    desired.sequences = vec![sequence(10)];
    desired.extensions = vec![ExtensionDefinition {
        name: "citext".to_owned(),
        schema: "shop".to_owned(),
    }];

    let changes = diff(&current, &desired);
    assert!(changes.iter().all(|change| !change.is_destructive()));
    assert_eq!(
        sql(&changes),
        [
            "CREATE EXTENSION IF NOT EXISTS \"citext\" WITH SCHEMA \"shop\"",
            "ALTER TYPE \"shop\".\"status\" ADD VALUE 'in ''review''' BEFORE 'published'",
            "ALTER TYPE \"shop\".\"status\" ADD VALUE 'archived'",
            "CREATE TYPE \"shop\".\"mood\" AS ENUM ('ok')",
            "ALTER SEQUENCE \"shop\".\"tickets\" AS bigint INCREMENT BY 10 MINVALUE 1 MAXVALUE 9223372036854775807 START WITH 1 NO CYCLE",
        ]
    );

    let reversed = diff(&desired, &current);
    assert!(reversed.iter().any(Change::is_destructive));
    assert_eq!(
        statements(&reversed),
        Err(DdlError::EnumLabelsChanged {
            name: name("status")
        })
    );
}

#[test]
fn a_partial_model_never_drops_what_it_does_not_declare() {
    let declared = DatabaseSchema::declared([TableDefinition::declared::<Customer>()]);
    let mut customers = TableDefinition::declared::<Customer>();
    customers.primary_key = Some(PrimaryKey {
        name: Some("customers_pkey".to_owned()),
        columns: vec!["id".to_owned()],
    });
    customers.unique_constraints = vec![
        UniqueConstraint {
            name: Some("customers_email_key".to_owned()),
            columns: vec!["email".to_owned()],
        },
        UniqueConstraint {
            name: Some("customers_nickname_key".to_owned()),
            columns: vec!["nickname".to_owned()],
        },
    ];
    customers.columns[4].default = Some(ColumnDefault::Sql("0".to_owned()));
    customers.indexes = posts().indexes;
    let mut current = database(vec![customers, users()]);
    current.enums = vec![EnumDefinition {
        name: name("mood"),
        labels: vec![],
    }];
    assert_eq!(diff(&current, &declared), []);

    // Reversed, the complete model drops what the partial one declares.
    let reversed = diff(&declared, &database(vec![]));
    assert_eq!(reversed, [Change::DropTable(name("customers"))]);
}

#[test]
fn dropping_an_unnamed_constraint_has_no_ddl() {
    let mut current = users();
    if let Some(key) = current.primary_key.as_mut() {
        key.name = None;
    }
    let mut desired = users();
    desired.primary_key = None;
    let changes = diff(&database(vec![current]), &database(vec![desired]));
    assert_eq!(
        statements(&changes),
        Err(DdlError::UnnamedConstraint {
            table: name("users")
        })
    );
}

#[test]
fn identifiers_are_always_quoted() {
    let mut table = TableDefinition::new(QualifiedName::new("odd \"schema\"", "Order"));
    table.columns = vec![column("select", "integer", true)];
    let changes = diff(&database(vec![]), &database(vec![table]));
    assert_eq!(
        sql(&changes),
        ["CREATE TABLE \"odd \"\"schema\"\"\".\"Order\" (\n    \"select\" integer\n)"]
    );
}

#[test]
fn the_diff_is_deterministic() {
    let current = database(vec![users()]);
    let desired = database(vec![posts(), users()]);
    assert_eq!(diff(&current, &desired), diff(&current, &desired));
}

// --- PostgreSQL ---------------------------------------------------------

async fn connect() -> Connection {
    let url = std::env::var("ELEPHANT_TEST_DATABASE_URL")
        .expect("set ELEPHANT_TEST_DATABASE_URL to run PostgreSQL tests");
    Connection::connect(&url).await.expect("connect")
}

async fn run(connection: &mut Connection, sql: &str) {
    connection
        .execute(&Elephant::new().raw(sql).to_sql())
        .await
        .unwrap_or_else(|error| panic!("{sql}: {error}"));
}

async fn apply(connection: &mut Connection, changes: &[Change]) {
    for statement in sql(changes) {
        run(connection, &statement).await;
    }
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn introspection_reads_every_kind_of_object() {
    let mut connection = connect().await;
    run(
        &mut connection,
        "DROP SCHEMA IF EXISTS m09_introspect CASCADE",
    )
    .await;
    run(&mut connection, "CREATE SCHEMA m09_introspect").await;
    for sql in [
        "CREATE EXTENSION citext WITH SCHEMA m09_introspect",
        "CREATE TYPE m09_introspect.status AS ENUM ('draft', 'published')",
        "CREATE SEQUENCE m09_introspect.tickets INCREMENT BY 5 START WITH 100",
        "CREATE TABLE m09_introspect.users (
             id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
             email m09_introspect.citext NOT NULL UNIQUE,
             name varchar(255),
             status m09_introspect.status NOT NULL DEFAULT 'draft',
             legacy serial,
             score integer CHECK (score >= 0),
             doubled integer GENERATED ALWAYS AS (score * 2) STORED,
             created_at timestamptz NOT NULL DEFAULT now()
         )",
        "CREATE TABLE m09_introspect.posts (
             id int4 NOT NULL,
             user_id bigint NOT NULL REFERENCES m09_introspect.users (id) ON DELETE CASCADE,
             title text NOT NULL,
             tags text[],
             CONSTRAINT posts_key PRIMARY KEY (id, user_id)
         )",
        "CREATE INDEX posts_title_lower ON m09_introspect.posts (lower(title)) WHERE tags IS NOT NULL",
        "CREATE UNIQUE INDEX posts_user_title ON m09_introspect.posts USING btree (user_id, title)",
        "CREATE INDEX posts_tags ON m09_introspect.posts USING gin (tags)",
    ] {
        run(&mut connection, sql).await;
    }

    let schema = introspect(&mut connection, &["m09_introspect", "pg_catalog"])
        .await
        .unwrap();
    assert_eq!(schema.coverage, Coverage::COMPLETE);
    assert_eq!(
        schema.extensions,
        [ExtensionDefinition {
            name: "citext".to_owned(),
            schema: "m09_introspect".to_owned(),
        }]
    );
    assert_eq!(
        schema.enums,
        [EnumDefinition {
            name: QualifiedName::new("m09_introspect", "status"),
            labels: vec!["draft".to_owned(), "published".to_owned()],
        }]
    );
    assert_eq!(
        schema.sequences,
        [SequenceDefinition {
            name: QualifiedName::new("m09_introspect", "tickets"),
            data_type: "bigint".to_owned(),
            start: 100,
            increment: 5,
            min: 1,
            max: i64::MAX,
            cycle: false,
        }]
    );
    let names: Vec<&str> = schema.tables.iter().map(|t| t.name.name.as_str()).collect();
    assert_eq!(names, ["posts", "users"]);

    let users = &schema.tables[1];
    let id = users.column("id").unwrap();
    assert_eq!(
        (id.data_type.as_str(), id.nullable, id.identity),
        ("bigint", false, Some(Identity::Always))
    );
    assert_eq!(id.default, None);
    assert_eq!(
        users.column("email").unwrap().data_type,
        "m09_introspect.citext"
    );
    assert_eq!(
        users.column("name").unwrap().data_type,
        "character varying(255)"
    );
    assert!(users.column("name").unwrap().nullable);
    let status = users.column("status").unwrap();
    assert_eq!(status.data_type, "m09_introspect.status");
    assert_eq!(
        status.default,
        Some(ColumnDefault::Sql(
            "'draft'::m09_introspect.status".to_owned()
        ))
    );
    assert_eq!(
        users.column("legacy").unwrap().default,
        Some(ColumnDefault::Sql(
            "nextval('m09_introspect.users_legacy_seq'::regclass)".to_owned()
        ))
    );
    assert_eq!(
        users.column("doubled").unwrap().generated,
        Some(GeneratedColumn {
            expression: "(score * 2)".to_owned(),
            stored: true,
        })
    );
    assert_eq!(
        users.column("created_at").unwrap().data_type,
        "timestamp with time zone"
    );
    assert_eq!(
        users.primary_key,
        Some(PrimaryKey {
            name: Some("users_pkey".to_owned()),
            columns: vec!["id".to_owned()],
        })
    );
    assert_eq!(
        users.unique_constraints,
        [UniqueConstraint {
            name: Some("users_email_key".to_owned()),
            columns: vec!["email".to_owned()],
        }]
    );
    assert_eq!(
        users.check_constraints,
        [CheckConstraint {
            name: Some("users_score_check".to_owned()),
            expression: "(score >= 0)".to_owned(),
        }]
    );
    assert_eq!(users.indexes, []);

    let posts = &schema.tables[0];
    assert_eq!(posts.column("id").unwrap().data_type, "integer");
    assert_eq!(posts.column("tags").unwrap().data_type, "text[]");
    assert_eq!(
        posts.primary_key,
        Some(PrimaryKey {
            name: Some("posts_key".to_owned()),
            columns: vec!["id".to_owned(), "user_id".to_owned()],
        })
    );
    assert_eq!(
        posts.foreign_keys,
        [ForeignKeyDefinition {
            name: Some("posts_user_id_fkey".to_owned()),
            columns: vec!["user_id".to_owned()],
            references: QualifiedName::new("m09_introspect", "users"),
            referenced_columns: vec!["id".to_owned()],
            on_delete: ReferentialAction::Cascade,
            on_update: ReferentialAction::NoAction,
        }]
    );
    assert_eq!(
        posts.indexes,
        [
            IndexDefinition {
                name: "posts_tags".to_owned(),
                keys: vec![IndexKey::Column("tags".to_owned())],
                unique: false,
                method: "gin".to_owned(),
                predicate: None,
            },
            IndexDefinition {
                name: "posts_title_lower".to_owned(),
                keys: vec![IndexKey::Expression("lower(title)".to_owned())],
                unique: false,
                method: "btree".to_owned(),
                predicate: Some("(tags IS NOT NULL)".to_owned()),
            },
            IndexDefinition {
                name: "posts_user_title".to_owned(),
                keys: vec![
                    IndexKey::Column("user_id".to_owned()),
                    IndexKey::Column("title".to_owned()),
                ],
                unique: true,
                method: "btree".to_owned(),
                predicate: None,
            },
        ]
    );

    // The citext type and functions belong to the extension; system
    // schemas are never read.
    assert!(
        schema
            .tables
            .iter()
            .all(|t| t.name.schema == "m09_introspect")
    );
    run(&mut connection, "DROP SCHEMA m09_introspect CASCADE").await;
}

/// A model with every kind of object the DDL renders, written the way
/// PostgreSQL prints types and expressions.
fn round_trip_model() -> DatabaseSchema {
    let schema = "m09_round_trip";
    let qualified = |table: &str| QualifiedName::new(schema, table);
    let mut accounts = TableDefinition::new(qualified("accounts"));
    let mut id = column("id", "bigint", false);
    id.identity = Some(Identity::ByDefault);
    let mut state = column("state", "m09_round_trip.state", false);
    state.default = Some(ColumnDefault::Sql(
        "'open'::m09_round_trip.state".to_owned(),
    ));
    let mut balance = column("balance", "numeric(12,2)", false);
    balance.default = Some(ColumnDefault::Sql("0".to_owned()));
    let mut doubled = column("doubled", "numeric", true);
    doubled.generated = Some(GeneratedColumn {
        expression: "(balance * (2)::numeric)".to_owned(),
        stored: true,
    });
    let mut ticket = column("ticket", "bigint", false);
    ticket.default = Some(ColumnDefault::Sql(
        "nextval('m09_round_trip.tickets'::regclass)".to_owned(),
    ));
    accounts.columns = vec![
        id,
        column("email", "character varying(255)", false),
        state,
        balance,
        doubled,
        ticket,
        column("opened", "timestamp with time zone", true),
    ];
    accounts.primary_key = Some(PrimaryKey {
        name: Some("accounts_pkey".to_owned()),
        columns: vec!["id".to_owned()],
    });
    accounts.unique_constraints = vec![UniqueConstraint {
        name: Some("accounts_email_key".to_owned()),
        columns: vec!["email".to_owned()],
    }];
    accounts.check_constraints = vec![CheckConstraint {
        name: Some("accounts_balance_check".to_owned()),
        expression: "(balance >= (0)::numeric)".to_owned(),
    }];
    accounts.indexes = vec![IndexDefinition {
        name: "accounts_email_lower".to_owned(),
        keys: vec![IndexKey::Expression("lower((email)::text)".to_owned())],
        unique: true,
        method: "btree".to_owned(),
        predicate: Some("(opened IS NOT NULL)".to_owned()),
    }];

    let mut entries = TableDefinition::new(qualified("entries"));
    entries.columns = vec![
        column("account_id", "bigint", false),
        column("position", "integer", false),
        column("tags", "text[]", true),
    ];
    entries.primary_key = Some(PrimaryKey {
        name: Some("entries_pkey".to_owned()),
        columns: vec!["account_id".to_owned(), "position".to_owned()],
    });
    entries.foreign_keys = vec![ForeignKeyDefinition {
        name: Some("entries_account_fkey".to_owned()),
        columns: vec!["account_id".to_owned()],
        references: qualified("accounts"),
        referenced_columns: vec!["id".to_owned()],
        on_delete: ReferentialAction::Cascade,
        on_update: ReferentialAction::Restrict,
    }];
    entries.indexes = vec![IndexDefinition {
        name: "entries_tags".to_owned(),
        keys: vec![IndexKey::Column("tags".to_owned())],
        unique: false,
        method: "gin".to_owned(),
        predicate: None,
    }];

    DatabaseSchema {
        tables: vec![accounts, entries],
        enums: vec![EnumDefinition {
            name: qualified("state"),
            labels: vec!["open".to_owned(), "closed".to_owned()],
        }],
        sequences: vec![SequenceDefinition {
            name: qualified("tickets"),
            data_type: "bigint".to_owned(),
            start: 1000,
            increment: 1,
            min: 1,
            max: 999_999,
            cycle: true,
        }],
        extensions: vec![],
        coverage: Coverage::COMPLETE,
    }
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn the_model_survives_a_round_trip_through_postgresql() {
    let mut connection = connect().await;
    run(
        &mut connection,
        "DROP SCHEMA IF EXISTS m09_round_trip CASCADE",
    )
    .await;
    run(&mut connection, "CREATE SCHEMA m09_round_trip").await;
    let empty = introspect(&mut connection, &["m09_round_trip"])
        .await
        .unwrap();
    assert_eq!(empty, DatabaseSchema::empty(Coverage::COMPLETE));

    let model = round_trip_model();
    apply(&mut connection, &diff(&empty, &model)).await;
    let introspected = introspect(&mut connection, &["m09_round_trip"])
        .await
        .unwrap();
    assert_eq!(diff(&introspected, &model), []);
    assert_eq!(diff(&model, &introspected), []);
    assert_eq!(introspected, model);

    // Changes applied to the database come back exactly.
    let mut changed = model.clone();
    changed.tables[0].columns.push(column("note", "text", true));
    changed.tables[0].columns[1].data_type = "text".to_owned();
    // PostgreSQL rewrites expressions over a column whose type changed, and
    // the model holds them as PostgreSQL prints them.
    changed.tables[0].indexes[0].keys = vec![IndexKey::Expression("lower(email)".to_owned())];
    changed.tables[1].indexes.clear();
    changed.enums[0].labels.insert(1, "frozen".to_owned());
    apply(&mut connection, &diff(&introspected, &changed)).await;
    let introspected = introspect(&mut connection, &["m09_round_trip"])
        .await
        .unwrap();
    assert_eq!(diff(&introspected, &changed), []);

    // Back to an empty schema.
    apply(&mut connection, &diff(&introspected, &empty)).await;
    let introspected = introspect(&mut connection, &["m09_round_trip"])
        .await
        .unwrap();
    assert_eq!(introspected, empty);
    run(&mut connection, "DROP SCHEMA m09_round_trip CASCADE").await;
}

#[test]
fn models_round_trip_through_json() {
    let mut model = round_trip_model();
    model.tables[0].columns[1].default = Some(ColumnDefault::Unspecified);
    model.tables[1].foreign_keys[0].name = None;
    model.extensions.push(ExtensionDefinition {
        name: "citext".to_owned(),
        schema: "odd \"schema\"\n".to_owned(),
    });
    let json = model.to_json();
    assert_eq!(DatabaseSchema::from_json(&json), Ok(model.clone()));
    assert_eq!(model.to_json(), json);

    let declared = DatabaseSchema::declared([
        TableDefinition::declared::<Customer>(),
        TableDefinition::declared::<Order>(),
    ]);
    assert_eq!(DatabaseSchema::from_json(&declared.to_json()), Ok(declared));

    let error = DatabaseSchema::from_json("{\"format\": 2}").unwrap_err();
    assert_eq!(
        error.to_string(),
        "invalid schema JSON: unsupported format 2"
    );
    let error = DatabaseSchema::from_json(&json.replace("\"nullable\": false", "\"nullable\": 0"))
        .unwrap_err();
    assert_eq!(
        error.to_string(),
        "invalid schema JSON: columns.nullable must be a boolean"
    );
}
