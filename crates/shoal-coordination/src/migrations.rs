//! The coordination schema: the tables of `shoal-coordination` that only it,
//! `shoal-spaces` and the daemon use, with the migrations that bring an
//! older database to this build's version. They live apart from the rest of
//! the subsystem so that two changes that each add a migration conflict
//! here.
use shoal_store::schema::{Floor, Migration, Schema, Step};

mod edits_in_log;

/// The coordination schema, whose version 1 holds what core's migrations
/// made of its tables.
pub static SCHEMA: Schema = Schema {
    name: "coordination",
    package: "crates/shoal-coordination",
    version: 10,
    floor: Floor::InCore,
    migrations: MIGRATIONS,
    rebuilds: &[4, 7],
    generated: include_str!("migrations/schema.sql"),
    handed_over: &[],
};

/// The schemas beside core that the stores of the subsystem's tests keep.
#[cfg(test)]
pub(crate) const TESTED: shoal_store::Schemas = &[&SCHEMA, &shoal_daemon_base::SCHEMA];

// Append schema changes in version order, each in
// `migrations/<version>_<name>.sql`, from version 2.
const MIGRATIONS: &[Migration] = &[
    (2, include_str!("migrations/0002_scope_records.sql"), None),
    (
        3,
        include_str!("migrations/0003_change_bookkeeping_records.sql"),
        None,
    ),
    (4, include_str!("migrations/0004_change_records.sql"), None),
    (5, include_str!("migrations/0005_code_records.sql"), None),
    (6, include_str!("migrations/0006_thread_states.sql"), None),
    (7, include_str!("migrations/0007_post_records.sql"), None),
    (
        8,
        include_str!("migrations/0008_switch_ends_owner.sql"),
        None,
    ),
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
];

#[cfg(test)]
mod tests;
