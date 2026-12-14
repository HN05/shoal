use shoal_store::schema::{Migration, Schema};

use crate::entries::{EntryKind, RevisionKind};

pub static SCHEMA: Schema = Schema {
    name: "apps",
    package: "crates/shoal-apps",
    version: 3,
    floor: 3,
    migrations: MIGRATIONS,
    rebuilds: &[],
    generated: include_str!("migrations/schema.sql"),
    kinds: &[EntryKind::INFO, RevisionKind::INFO],
};

const MIGRATIONS: &[Migration] = &[];

#[cfg(test)]
mod tests;
