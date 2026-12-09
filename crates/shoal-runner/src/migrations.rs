//! The runner's schema: the tables of `shoal-runner` that only it and the
//! daemon use, with the migrations that bring an older database to this
//! build's version. They live apart from the rest of the subsystem so that
//! two changes that each add a migration conflict here.
use shoal_store::schema::{FieldEdit, Migration, Schema, Step};

/// The runner's schema.
pub static SCHEMA: Schema = Schema {
    name: "runner",
    package: "crates/shoal-runner",
    version: 11,
    floor: 5,
    migrations: MIGRATIONS,
    rebuilds: &[],
    generated: include_str!("migrations/schema.sql"),
    kinds: &[],
    table_references: &[],
};

/// The schemas beside core that the stores of the subsystem's tests keep.
#[cfg(test)]
pub(crate) const TESTED: shoal_store::Schemas = &[&SCHEMA, &shoal_daemon_base::SCHEMA];

// Append schema changes in version order, each in
// `migrations/<version>_<name>.sql`.
const MIGRATIONS: &[Migration] = &[
    (
        6,
        include_str!("migrations/0006_launches_without_pool_roles.sql"),
        Some(Step::Fields(&[FieldEdit::drop(
            "trigger_runs",
            "launch",
            &["launch", "pooled"],
        )])),
    ),
    (
        7,
        include_str!("migrations/0007_trigger_subjects.sql"),
        None,
    ),
    (
        8,
        include_str!("migrations/0008_trigger_run_items.sql"),
        Some(Step::Fields(&[FieldEdit::rename(
            "trigger_runs",
            "record",
            &["issue"],
            "item",
        )])),
    ),
    (
        9,
        include_str!("migrations/0009_trigger_consumptions.sql"),
        None,
    ),
    (
        10,
        include_str!("migrations/0010_claim_stops.sql"),
        Some(Step::Fields(&[FieldEdit::rename(
            "ci_job_claims",
            "record",
            &["cut_short"],
            "stop",
        )])),
    ),
    (
        11,
        include_str!("migrations/0011_skip_queue_permission.sql"),
        Some(Step::Fields(&[FieldEdit::rename(
            "trigger_runs",
            "launch",
            &["launch", "permissions", "limits"],
            "skip_queue",
        )])),
    ),
];

#[cfg(test)]
mod tests;
