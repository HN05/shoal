//! The runner's schema: the tables of `shoal-runner` that only it and the
//! daemon use, with the migrations that bring an older database to this
//! build's version. They live apart from the rest of the subsystem so that
//! two changes that each add a migration conflict here.
use shoal_store::schema::{Floor, Migration, Schema};

/// The runner's schema, whose version 1 holds what core's migrations made
/// of its tables.
pub static SCHEMA: Schema = Schema {
    name: "runner",
    package: "crates/shoal-runner",
    version: 4,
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
];

#[cfg(test)]
mod tests;
