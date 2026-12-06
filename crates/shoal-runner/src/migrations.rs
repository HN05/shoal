//! The runner's schema: the tables of `shoal-runner` that only it and the
//! daemon use, with the migrations that bring an older database to this
//! build's version. They live apart from the rest of the subsystem so that
//! two changes that each add a migration conflict here.
use shoal_store::schema::{FieldEdit, Floor, Migration, Schema, Step};

/// The runner's schema, whose version 1 holds what core's migrations made
/// of its tables.
pub static SCHEMA: Schema = Schema {
    name: "runner",
    package: "crates/shoal-runner",
    version: 7,
    floor: Floor::InCore,
    migrations: MIGRATIONS,
    rebuilds: &[],
    generated: include_str!("migrations/schema.sql"),
    handed_over: &[],
};

/// The schemas beside core that the stores of the subsystem's tests keep.
#[cfg(test)]
pub(crate) const TESTED: shoal_store::Schemas = &[&SCHEMA, &shoal_daemon_base::SCHEMA];

// Append schema changes in version order, each in
// `migrations/<version>_<name>.sql`, from version 2.
const MIGRATIONS: &[Migration] = &[
    (2, include_str!("migrations/0002_job_records.sql"), None),
    (3, include_str!("migrations/0003_trigger_records.sql"), None),
    (4, include_str!("migrations/0004_ci_job_claims.sql"), None),
    (
        5,
        include_str!("migrations/0005_control_any_space.sql"),
        Some(Step::Fields(&[FieldEdit::rename(
            "trigger_runs",
            "launch",
            &["launch", "permissions", "any_space"],
            "control_any_space",
        )])),
    ),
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
];

#[cfg(test)]
mod tests;
