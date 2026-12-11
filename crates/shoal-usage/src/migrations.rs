//! The usage schema, which holds no tables: its records are the change
//! log's usage class, which core's tables keep, and the record kinds of its
//! readings.
use shoal_store::schema::{ABSENT_AT_FLOOR, Migration, Schema};

use crate::{drift::DriftKind, positions::PositionKind};

pub static SCHEMA: Schema = Schema {
    name: "usage",
    package: "crates/shoal-usage",
    version: 2,
    floor: ABSENT_AT_FLOOR,
    migrations: MIGRATIONS,
    rebuilds: &[],
    generated: include_str!("migrations/schema.sql"),
    kinds: &[PositionKind::INFO, DriftKind::INFO],
    table_references: &[],
};

const MIGRATIONS: &[Migration] = &[
    (
        1,
        include_str!("migrations/0001_reading_positions.sql"),
        None,
    ),
    (2, include_str!("migrations/0002_drifts.sql"), None),
];

#[cfg(test)]
mod tests;
