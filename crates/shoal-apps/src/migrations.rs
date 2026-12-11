use shoal_store::schema::{Migration, Schema, Step};

use crate::entries::{EntryKind, RevisionKind};

mod records;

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

const MIGRATIONS: &[Migration] = &[(
    3,
    include_str!("migrations/0003_entries_in_records.sql"),
    Some(Step::Before(records::move_into_records)),
)];

#[cfg(test)]
mod tests;
