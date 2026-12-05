//! The apps' schema: the record kinds of `shoal-apps`, with the migrations that
//! bring an older database to this build's version. They live apart from the
//! rest of the subsystem so that two changes that each add a migration
//! conflict here.
use shoal_store::schema::{Floor, Migration, Schema, Step};

use crate::entries::{EntryKind, RevisionKind};

mod records;

/// The apps' schema, whose version 1 holds what core's migrations made of
/// its tables.
pub static SCHEMA: Schema = Schema {
    name: "apps",
    package: "crates/shoal-apps",
    version: 3,
    floor: Floor::InCore,
    migrations: MIGRATIONS,
    rebuilds: &[],
    generated: include_str!("migrations/schema.sql"),
    handed_over: &[],
    kinds: &[EntryKind::INFO, RevisionKind::INFO],
    table_references: &[],
};

// Append schema changes in version order, each in
// `migrations/<version>_<name>.sql`, from version 2.
const MIGRATIONS: &[Migration] = &[
    (2, include_str!("migrations/0002_entry_records.sql"), None),
    (
        3,
        include_str!("migrations/0003_entries_in_records.sql"),
        Some(Step::Before(records::move_into_records)),
    ),
];

#[cfg(test)]
mod tests;
