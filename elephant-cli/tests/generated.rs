//! The code `schema pull` generated for `tests/snapshots/m10_pull.rs`
//! compiles, and describes the tables it was pulled from.

#[path = "snapshots/m10_pull.rs"]
#[allow(dead_code)]
mod m10_pull;

use elephant::TableSchema;

#[test]
fn pulled_structs_compile_and_describe_their_tables() {
    let accounts = m10_pull::Accounts::columns();
    let names: Vec<&str> = accounts
        .iter()
        .map(|column| column.name().as_str())
        .collect();
    assert_eq!(
        names,
        [
            "id",
            "email",
            "nickname",
            "status",
            "created_at",
            "balance",
            "external_id",
            "settings",
            "tags",
            "type",
            "Display Name"
        ]
    );
    assert!(accounts[0].is_primary_key() && accounts[0].is_identity());
    assert!(accounts[1].is_unique());
    let entries = m10_pull::Entries::columns();
    assert!(entries[0].foreign_key().is_some());
    assert_eq!(m10_pull::Status::Draft, m10_pull::Status::Draft);
}

#[test]
fn the_snapshot_is_formatted() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/snapshots/m10_pull.rs");
    let Ok(status) = std::process::Command::new("rustfmt")
        .args(["--check", "--edition", "2024", path])
        .status()
    else {
        // rustfmt is not installed here.
        return;
    };
    assert!(status.success(), "the generated code is not rustfmt clean");
}
