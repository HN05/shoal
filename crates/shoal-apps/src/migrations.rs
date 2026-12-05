//! The apps' schema: the record kinds of `shoal-apps`, with the migrations that
//! bring an older database to this build's version. They live apart from the
//! rest of the subsystem so that two changes that each add a migration
//! conflict here.
use shoal_store::schema::{Migration, Schema, Step};

use crate::entries::{EntryKind, RevisionKind};

mod records;

/// The apps' schema.
pub static SCHEMA: Schema = Schema {
    name: "apps",
    package: "crates/shoal-apps",
    version: 3,
    floor: 2,
    migrations: MIGRATIONS,
    rebuilds: &[],
    generated: include_str!("migrations/schema.sql"),
    kinds: &[EntryKind::INFO, RevisionKind::INFO],
    table_references: &[],
};

// Append schema changes in version order, each in
// `migrations/<version>_<name>.sql`.
const MIGRATIONS: &[Migration] = &[(
    3,
    include_str!("migrations/0003_entries_in_records.sql"),
    Some(Step::Before(records::move_into_records)),
)];

#[cfg(test)]
mod tests;
