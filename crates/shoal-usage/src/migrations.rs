//! The usage schema, which holds no tables: its records are the change
//! log's usage class, which core's tables keep, and the record kinds of its
//! readings.
use shoal_store::schema::{ABSENT_AT_FLOOR, Migration, Schema};

use crate::{
    accounts::AccountKind,
    drift::DriftKind,
    positions::PositionKind,
    summaries::{CountedKind, SummaryKind},
};

pub static SCHEMA: Schema = Schema {
    name: "usage",
    package: "crates/shoal-usage",
    version: 4,
    floor: ABSENT_AT_FLOOR,
    migrations: MIGRATIONS,
    rebuilds: &[],
    generated: include_str!("migrations/schema.sql"),
    kinds: &[
        AccountKind::INFO,
        PositionKind::INFO,
        DriftKind::INFO,
        SummaryKind::INFO,
        CountedKind::INFO,
    ],
    table_references: &[],
};

const MIGRATIONS: &[Migration] = &[
    (
        1,
        include_str!("migrations/0001_reading_positions.sql"),
        None,
    ),
    (2, include_str!("migrations/0002_drifts.sql"), None),
    (3, include_str!("migrations/0003_summaries.sql"), None),
    (4, include_str!("migrations/0004_accounts.sql"), None),
];

#[cfg(test)]
mod tests;
