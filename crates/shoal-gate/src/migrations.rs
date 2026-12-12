use shoal_store::schema::{ABSENT_AT_FLOOR, Migration, Schema, Step};

use crate::store::{SessionKind, VerdictKind};

mod records;

pub static SCHEMA: Schema = Schema {
    name: "gate",
    package: "crates/shoal-gate",
    version: 3,
    floor: ABSENT_AT_FLOOR,
    migrations: MIGRATIONS,
    rebuilds: &[2],
    generated: include_str!("migrations/schema.sql"),
    kinds: &[SessionKind::INFO, VerdictKind::INFO],
    table_references: &[],
};

const MIGRATIONS: &[Migration] = &[
    (1, include_str!("migrations/0001_gate.sql"), None),
    (
        2,
        include_str!("migrations/0002_space_references.sql"),
        None,
    ),
    (
        3,
        include_str!("migrations/0003_records.sql"),
        Some(Step::Before(records::move_into_records)),
    ),
];

#[cfg(test)]
mod tests;
