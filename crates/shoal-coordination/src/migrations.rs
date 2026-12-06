//! The coordination schema: the tables of `shoal-coordination` that only it,
//! `shoal-spaces` and the daemon use, with the migrations that bring an
//! older database to this build's version. They live apart from the rest of
//! the subsystem so that two changes that each add a migration conflict
//! here.
use shoal_store::schema::{Migration, Schema, Step};

mod edits_in_log;

/// The coordination schema.
pub static SCHEMA: Schema = Schema {
    name: "coordination",
    package: "crates/shoal-coordination",
    version: 11,
    floor: 8,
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
        9,
        include_str!("migrations/0009_edits_in_log.sql"),
        Some(Step::After(edits_in_log::move_edits)),
    ),
    (
        10,
        include_str!("migrations/0010_drop_space_changes.sql"),
        None,
    ),
    (
        11,
        include_str!("migrations/0011_stranded_findings.sql"),
        None,
    ),
];

#[cfg(test)]
mod tests;
