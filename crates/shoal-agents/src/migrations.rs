//! The agents schema: the tables of `shoal-agents` that only it and the
//! daemon use, with the migrations that bring an older database to this
//! build's version. They live apart from the rest of the subsystem so
//! that two changes that each add a migration conflict here.
use shoal_store::kinds::OnRemove::Cascade;
use shoal_store::repositories::table_reference;
use shoal_store::schema::{FieldEdit, Migration, Schema, Step, TableReference};

/// The agents schema.
pub static SCHEMA: Schema = Schema {
    name: "agents",
    package: "crates/shoal-agents",
    version: 19,
    floor: 11,
    migrations: MIGRATIONS,
    rebuilds: &[19],
    generated: include_str!("migrations/schema.sql"),
    kinds: &[],
    table_references: TABLE_REFERENCES,
};

/// The schemas beside core that the stores of the subsystem's tests keep.
#[cfg(test)]
pub(crate) const TESTED: shoal_store::Schemas = &[&SCHEMA, &shoal_daemon_base::SCHEMA];

/// The columns of the schema's tables that name a repository's record.
const TABLE_REFERENCES: &[TableReference] =
    &[table_reference("failed_launches", "repository_id", Cascade)];

// Append schema changes in version order, each in
// `migrations/<version>_<name>.sql`.
const MIGRATIONS: &[Migration] = &[
    (
        12,
        include_str!("migrations/0012_execution_stop_requests.sql"),
        None,
    ),
    (
        13,
        include_str!("migrations/0013_no_placement_blockers.sql"),
        None,
    ),
    (
        14,
        include_str!("migrations/0014_no_saved_file_imports.sql"),
        None,
    ),
    (15, include_str!("migrations/0015_queue_waits.sql"), None),
    (
        16,
        include_str!("migrations/0016_skip_queue_permission.sql"),
        Some(Step::Fields(&[
            FieldEdit::rename(
                "agent_operations",
                "record",
                &["restart", "change", "set", "limits"],
                "skip_queue",
            ),
            FieldEdit::value(
                "agent_operations",
                "record",
                &["restart", "change", "dropped"],
                "limits",
                "skip_queue",
            ),
            FieldEdit::rename(
                "saved_work",
                "record",
                &["narrowing", "limits"],
                "skip_queue",
            ),
            FieldEdit::rename(
                "queue_entries",
                "record",
                &["narrowing", "limits"],
                "skip_queue",
            ),
            FieldEdit::rename("failed_launches", "narrowing", &["limits"], "skip_queue"),
        ])),
    ),
    (
        17,
        include_str!("migrations/0017_turn_retry_limits.sql"),
        None,
    ),
    (
        18,
        include_str!("migrations/0018_no_blocker_bases.sql"),
        Some(Step::Fields(&[FieldEdit::drop(
            "queue_entries",
            "record",
            &["entry", "base_branch"],
        )])),
    ),
    (
        19,
        include_str!("migrations/0019_repository_references.sql"),
        None,
    ),
];

#[cfg(test)]
mod tests;
