//! Compares two schema models. The result says how to turn `current` into
//! `desired`; nothing here touches a database.

use super::model::{
    CheckConstraint, ColumnDefault, ColumnDefinition, Coverage, DatabaseSchema, EnumDefinition,
    ExtensionDefinition, ForeignKeyDefinition, Identity, IndexDefinition, PrimaryKey,
    QualifiedName, SequenceDefinition, TableDefinition, UniqueConstraint,
};

/// One schema change. Renames are never inferred: a renamed column is a
/// `DropColumn` and an `AddColumn`, and keeping its data needs a manual
/// `ALTER TABLE ... RENAME`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    CreateExtension(ExtensionDefinition),
    DropExtension(ExtensionDefinition),
    CreateEnum(EnumDefinition),
    /// `ALTER TYPE ... ADD VALUE`, placed before `before` or at the end.
    AddEnumValue {
        name: QualifiedName,
        value: String,
        before: Option<String>,
    },
    /// Labels removed or reordered: PostgreSQL cannot do this in place.
    ChangeEnumLabels {
        current: EnumDefinition,
        desired: EnumDefinition,
    },
    DropEnum(EnumDefinition),
    CreateSequence(SequenceDefinition),
    AlterSequence(SequenceDefinition),
    DropSequence(SequenceDefinition),
    /// The table with its columns, primary key, unique and check
    /// constraints. Its indexes and foreign keys are separate changes.
    CreateTable(TableDefinition),
    DropTable(QualifiedName),
    AddColumn {
        table: QualifiedName,
        column: ColumnDefinition,
    },
    DropColumn {
        table: QualifiedName,
        column: String,
    },
    AlterColumnType {
        table: QualifiedName,
        column: String,
        current: String,
        desired: String,
    },
    SetDefault {
        table: QualifiedName,
        column: String,
        default: String,
    },
    DropDefault {
        table: QualifiedName,
        column: String,
    },
    SetNotNull {
        table: QualifiedName,
        column: String,
    },
    DropNotNull {
        table: QualifiedName,
        column: String,
    },
    AddIdentity {
        table: QualifiedName,
        column: String,
        identity: Identity,
    },
    SetIdentity {
        table: QualifiedName,
        column: String,
        identity: Identity,
    },
    DropIdentity {
        table: QualifiedName,
        column: String,
    },
    AddPrimaryKey {
        table: QualifiedName,
        key: PrimaryKey,
    },
    DropPrimaryKey {
        table: QualifiedName,
        key: PrimaryKey,
    },
    AddForeignKey {
        table: QualifiedName,
        key: ForeignKeyDefinition,
    },
    DropForeignKey {
        table: QualifiedName,
        key: ForeignKeyDefinition,
    },
    AddUnique {
        table: QualifiedName,
        constraint: UniqueConstraint,
    },
    DropUnique {
        table: QualifiedName,
        constraint: UniqueConstraint,
    },
    AddCheck {
        table: QualifiedName,
        constraint: CheckConstraint,
    },
    DropCheck {
        table: QualifiedName,
        constraint: CheckConstraint,
    },
    CreateIndex {
        table: QualifiedName,
        index: IndexDefinition,
    },
    DropIndex {
        table: QualifiedName,
        index: IndexDefinition,
    },
}

impl Change {
    /// Whether applying the change can lose data or fail on existing rows:
    /// dropping a table, column, sequence or enum, a type change that is
    /// not a known widening, `SET NOT NULL`, a `NOT NULL` column added
    /// without a default, and enum labels removed or reordered.
    pub fn is_destructive(&self) -> bool {
        match self {
            Self::DropTable(_)
            | Self::DropColumn { .. }
            | Self::DropSequence(_)
            | Self::DropEnum(_)
            | Self::ChangeEnumLabels { .. }
            | Self::SetNotNull { .. } => true,
            Self::AlterColumnType {
                current, desired, ..
            } => !is_widening(current, desired),
            Self::AddColumn { column, .. } => {
                !column.nullable
                    && column.default.is_none()
                    && column.identity.is_none()
                    && column.generated.is_none()
            }
            _ => false,
        }
    }

    /// The order changes are applied in, so each one's dependencies exist:
    /// extensions, types and sequences first; foreign keys dropped before
    /// what they reference and added after it; types and sequences dropped
    /// last.
    fn phase(&self) -> u8 {
        match self {
            Self::CreateExtension(_) => 0,
            Self::CreateEnum(_) | Self::AddEnumValue { .. } | Self::ChangeEnumLabels { .. } => 1,
            Self::CreateSequence(_) | Self::AlterSequence(_) => 2,
            Self::DropForeignKey { .. } => 3,
            Self::DropIndex { .. } => 4,
            Self::DropCheck { .. } | Self::DropUnique { .. } | Self::DropPrimaryKey { .. } => 5,
            Self::DropTable(_) => 6,
            Self::DropColumn { .. } => 7,
            Self::CreateTable(_) => 8,
            Self::AddColumn { .. } => 9,
            Self::DropDefault { .. } | Self::DropIdentity { .. } => 10,
            Self::AlterColumnType { .. } => 11,
            Self::SetDefault { .. } | Self::SetIdentity { .. } => 12,
            Self::DropNotNull { .. } | Self::SetNotNull { .. } => 13,
            Self::AddIdentity { .. } => 14,
            Self::AddPrimaryKey { .. } => 15,
            Self::AddUnique { .. } | Self::AddCheck { .. } => 16,
            Self::CreateIndex { .. } => 17,
            Self::AddForeignKey { .. } => 18,
            Self::DropSequence(_) => 19,
            Self::DropEnum(_) => 20,
            Self::DropExtension(_) => 21,
        }
    }
}

/// Type changes PostgreSQL makes without losing values.
fn is_widening(current: &str, desired: &str) -> bool {
    const INTEGERS: [&str; 3] = ["smallint", "integer", "bigint"];
    let rank = |name| INTEGERS.iter().position(|integer| *integer == name);
    if let (Some(current), Some(desired)) = (rank(current), rank(desired)) {
        return current < desired;
    }
    if current == "real" && desired == "double precision" {
        return true;
    }
    let varchar_length = |name: &str| {
        name.strip_prefix("character varying(")
            .and_then(|rest| rest.strip_suffix(')'))
            .and_then(|length| length.parse::<u32>().ok())
    };
    match (varchar_length(current), desired) {
        (Some(_), "text" | "character varying") => true,
        (Some(current), desired) => {
            varchar_length(desired).is_some_and(|desired| desired >= current)
        }
        (None, "text") => current == "character varying",
        (None, _) => false,
    }
}

/// The changes that turn `current` into `desired`, in an order that
/// respects dependencies. The result is deterministic: it follows the
/// models' order, which introspection and `DatabaseSchema::declared` sort.
///
/// Objects are added and dropped as [`Coverage`](super::Coverage) allows.
pub fn diff(current: &DatabaseSchema, desired: &DatabaseSchema) -> Vec<Change> {
    let mut changes = Vec::new();
    let allowed = |complete: fn(&Coverage) -> bool| Allowed {
        add: complete(&current.coverage),
        drop: complete(&desired.coverage),
    };

    extensions(
        &mut changes,
        &current.extensions,
        &desired.extensions,
        allowed(|c| c.extensions),
    );
    enums(
        &mut changes,
        &current.enums,
        &desired.enums,
        allowed(|c| c.enums),
    );
    sequences(
        &mut changes,
        &current.sequences,
        &desired.sequences,
        allowed(|c| c.sequences),
    );

    let kinds = Kinds {
        foreign_keys: allowed(|c| c.foreign_keys),
        unique_constraints: allowed(|c| c.unique_constraints),
        check_constraints: allowed(|c| c.check_constraints),
        indexes: allowed(|c| c.indexes),
    };
    let tables = allowed(|c| c.tables);
    for table in &desired.tables {
        match current.table(&table.name) {
            Some(existing) => table_changes(&mut changes, existing, table, kinds),
            None if tables.add => create_table(&mut changes, table),
            None => {}
        }
    }
    if tables.drop {
        for table in &current.tables {
            if desired.table(&table.name).is_none() {
                for key in &table.foreign_keys {
                    changes.push(Change::DropForeignKey {
                        table: table.name.clone(),
                        key: key.clone(),
                    });
                }
                changes.push(Change::DropTable(table.name.clone()));
            }
        }
    }

    changes.sort_by_key(Change::phase);
    changes
}

/// Whether objects of a kind may be added and dropped.
#[derive(Clone, Copy)]
struct Allowed {
    add: bool,
    drop: bool,
}

#[derive(Clone, Copy)]
struct Kinds {
    foreign_keys: Allowed,
    unique_constraints: Allowed,
    check_constraints: Allowed,
    indexes: Allowed,
}

fn extensions(
    changes: &mut Vec<Change>,
    current: &[ExtensionDefinition],
    desired: &[ExtensionDefinition],
    allowed: Allowed,
) {
    for extension in desired {
        if allowed.add
            && !current
                .iter()
                .any(|existing| existing.name == extension.name)
        {
            changes.push(Change::CreateExtension(extension.clone()));
        }
    }
    for extension in current {
        if allowed.drop && !desired.iter().any(|wanted| wanted.name == extension.name) {
            changes.push(Change::DropExtension(extension.clone()));
        }
    }
}

fn enums(
    changes: &mut Vec<Change>,
    current: &[EnumDefinition],
    desired: &[EnumDefinition],
    allowed: Allowed,
) {
    for wanted in desired {
        let Some(existing) = current.iter().find(|existing| existing.name == wanted.name) else {
            if allowed.add {
                changes.push(Change::CreateEnum(wanted.clone()));
            }
            continue;
        };
        if existing.labels == wanted.labels {
            continue;
        }
        let kept: Vec<&String> = wanted
            .labels
            .iter()
            .filter(|label| existing.labels.contains(label))
            .collect();
        let appended_only = kept.len() == existing.labels.len()
            && kept
                .iter()
                .zip(&existing.labels)
                .all(|(kept, label)| *kept == label);
        if !appended_only {
            changes.push(Change::ChangeEnumLabels {
                current: existing.clone(),
                desired: wanted.clone(),
            });
            continue;
        }
        for (position, label) in wanted.labels.iter().enumerate() {
            if existing.labels.contains(label) {
                continue;
            }
            let before = wanted.labels[position + 1..]
                .iter()
                .find(|next| existing.labels.contains(next))
                .cloned();
            changes.push(Change::AddEnumValue {
                name: wanted.name.clone(),
                value: label.clone(),
                before,
            });
        }
    }
    for existing in current {
        if allowed.drop && !desired.iter().any(|wanted| wanted.name == existing.name) {
            changes.push(Change::DropEnum(existing.clone()));
        }
    }
}

fn sequences(
    changes: &mut Vec<Change>,
    current: &[SequenceDefinition],
    desired: &[SequenceDefinition],
    allowed: Allowed,
) {
    for wanted in desired {
        match current.iter().find(|existing| existing.name == wanted.name) {
            None if allowed.add => changes.push(Change::CreateSequence(wanted.clone())),
            None => {}
            Some(existing) if existing != wanted => {
                changes.push(Change::AlterSequence(wanted.clone()));
            }
            Some(_) => {}
        }
    }
    for existing in current {
        if allowed.drop && !desired.iter().any(|wanted| wanted.name == existing.name) {
            changes.push(Change::DropSequence(existing.clone()));
        }
    }
}

fn create_table(changes: &mut Vec<Change>, table: &TableDefinition) {
    let mut created = table.clone();
    created.foreign_keys.clear();
    created.indexes.clear();
    changes.push(Change::CreateTable(created));
    for key in &table.foreign_keys {
        changes.push(Change::AddForeignKey {
            table: table.name.clone(),
            key: key.clone(),
        });
    }
    for index in &table.indexes {
        changes.push(Change::CreateIndex {
            table: table.name.clone(),
            index: index.clone(),
        });
    }
}

fn table_changes(
    changes: &mut Vec<Change>,
    current: &TableDefinition,
    desired: &TableDefinition,
    kinds: Kinds,
) {
    let name = &desired.name;
    for column in &desired.columns {
        match current.column(&column.name) {
            None => changes.push(Change::AddColumn {
                table: name.clone(),
                column: column.clone(),
            }),
            Some(existing) => column_changes(changes, name, existing, column),
        }
    }
    for column in &current.columns {
        if desired.column(&column.name).is_none() {
            changes.push(Change::DropColumn {
                table: name.clone(),
                column: column.name.clone(),
            });
        }
    }

    let same_key = |left: &PrimaryKey, right: &PrimaryKey| {
        left.columns == right.columns && same_name(&left.name, &right.name)
    };
    match (&current.primary_key, &desired.primary_key) {
        (Some(existing), Some(wanted)) if same_key(existing, wanted) => {}
        (existing, wanted) => {
            if let Some(key) = existing {
                changes.push(Change::DropPrimaryKey {
                    table: name.clone(),
                    key: key.clone(),
                });
            }
            if let Some(key) = wanted {
                changes.push(Change::AddPrimaryKey {
                    table: name.clone(),
                    key: key.clone(),
                });
            }
        }
    }

    // A partial model, as declared in Rust, cannot say which referential
    // actions it wants, so a key it declares matches one with any actions.
    let compare_actions = kinds.foreign_keys.drop;
    let same_foreign_key = |left: &ForeignKeyDefinition, right: &ForeignKeyDefinition| {
        same_name(&left.name, &right.name)
            && left.columns == right.columns
            && left.references == right.references
            && left.referenced_columns == right.referenced_columns
            && (!compare_actions
                || (left.on_delete == right.on_delete && left.on_update == right.on_update))
    };
    paired(
        &current.foreign_keys,
        &desired.foreign_keys,
        kinds.foreign_keys,
        same_foreign_key,
        |key| Change::DropForeignKey {
            table: name.clone(),
            key: key.clone(),
        },
        |key| Change::AddForeignKey {
            table: name.clone(),
            key: key.clone(),
        },
        changes,
    );

    paired(
        &current.unique_constraints,
        &desired.unique_constraints,
        kinds.unique_constraints,
        |left, right| same_name(&left.name, &right.name) && left.columns == right.columns,
        |constraint| Change::DropUnique {
            table: name.clone(),
            constraint: constraint.clone(),
        },
        |constraint| Change::AddUnique {
            table: name.clone(),
            constraint: constraint.clone(),
        },
        changes,
    );
    paired(
        &current.check_constraints,
        &desired.check_constraints,
        kinds.check_constraints,
        |left, right| same_name(&left.name, &right.name) && left.expression == right.expression,
        |constraint| Change::DropCheck {
            table: name.clone(),
            constraint: constraint.clone(),
        },
        |constraint| Change::AddCheck {
            table: name.clone(),
            constraint: constraint.clone(),
        },
        changes,
    );
    paired(
        &current.indexes,
        &desired.indexes,
        kinds.indexes,
        |left, right| left == right,
        |index| Change::DropIndex {
            table: name.clone(),
            index: index.clone(),
        },
        |index| Change::CreateIndex {
            table: name.clone(),
            index: index.clone(),
        },
        changes,
    );
}

/// Drops each current item with no equal desired item, and adds each
/// desired item with no equal current item, as far as `allowed` permits. A
/// changed item is both.
fn paired<T>(
    current: &[T],
    desired: &[T],
    allowed: Allowed,
    same: impl Fn(&T, &T) -> bool,
    drop: impl Fn(&T) -> Change,
    add: impl Fn(&T) -> Change,
    changes: &mut Vec<Change>,
) {
    for existing in current {
        if allowed.drop && !desired.iter().any(|wanted| same(existing, wanted)) {
            changes.push(drop(existing));
        }
    }
    for wanted in desired {
        if allowed.add && !current.iter().any(|existing| same(existing, wanted)) {
            changes.push(add(wanted));
        }
    }
}

/// An undeclared constraint name matches any name PostgreSQL chose.
fn same_name(left: &Option<String>, right: &Option<String>) -> bool {
    match (left, right) {
        (Some(left), Some(right)) => left == right,
        _ => true,
    }
}

fn column_changes(
    changes: &mut Vec<Change>,
    table: &QualifiedName,
    current: &ColumnDefinition,
    desired: &ColumnDefinition,
) {
    let column = || desired.name.clone();
    if current.generated != desired.generated {
        // A generation expression cannot be added to or removed from a
        // column in place, so the column is recreated.
        changes.push(Change::DropColumn {
            table: table.clone(),
            column: column(),
        });
        changes.push(Change::AddColumn {
            table: table.clone(),
            column: desired.clone(),
        });
        return;
    }
    if current.data_type != desired.data_type {
        changes.push(Change::AlterColumnType {
            table: table.clone(),
            column: column(),
            current: current.data_type.clone(),
            desired: desired.data_type.clone(),
        });
    }
    match (&current.default, &desired.default) {
        (_, Some(ColumnDefault::Unspecified)) | (Some(ColumnDefault::Unspecified), _) => {}
        (Some(ColumnDefault::Sql(_)), None) => changes.push(Change::DropDefault {
            table: table.clone(),
            column: column(),
        }),
        (existing, Some(ColumnDefault::Sql(wanted))) => {
            if existing.as_ref() != Some(&ColumnDefault::Sql(wanted.clone())) {
                changes.push(Change::SetDefault {
                    table: table.clone(),
                    column: column(),
                    default: wanted.clone(),
                });
            }
        }
        (None, None) => {}
    }
    match (current.identity, desired.identity) {
        (None, Some(identity)) => changes.push(Change::AddIdentity {
            table: table.clone(),
            column: column(),
            identity,
        }),
        (Some(_), None) => changes.push(Change::DropIdentity {
            table: table.clone(),
            column: column(),
        }),
        (Some(existing), Some(wanted)) if existing != wanted => changes.push(Change::SetIdentity {
            table: table.clone(),
            column: column(),
            identity: wanted,
        }),
        _ => {}
    }
    // Applied before `AddIdentity`, which needs a NOT NULL column.
    if current.nullable != desired.nullable {
        changes.push(if desired.nullable {
            Change::DropNotNull {
                table: table.clone(),
                column: column(),
            }
        } else {
            Change::SetNotNull {
                table: table.clone(),
                column: column(),
            }
        });
    }
}
