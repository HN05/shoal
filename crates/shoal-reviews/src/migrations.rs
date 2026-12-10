//! The reviews' schema: the tables of `shoal-reviews`, with the migrations
//! that bring an older database to this build's version. They live apart
//! from the rest of the subsystem so that two changes that each add a
//! migration conflict here.
use shoal_store::schema::{FieldEdit, Migration, Schema, Step};

use crate::influences::InfluencesKind;
use crate::store::{records::ReviewKind, reopens::ReopenKind};

mod records;

/// The reviews' schema.
pub static SCHEMA: Schema = Schema {
    name: "reviews",
    package: "crates/shoal-reviews",
    version: 9,
    floor: 4,
    migrations: MIGRATIONS,
    rebuilds: &[5, 6],
    generated: include_str!("migrations/schema.sql"),
    kinds: &[InfluencesKind::INFO, ReviewKind::INFO, ReopenKind::INFO],
    table_references: &[],
};

// Append schema changes in version order, each in
// `migrations/<version>_<name>.sql`.
const MIGRATIONS: &[Migration] = &[
    (5, include_str!("migrations/0005_review_failures.sql"), None),
    (
        6,
        include_str!("migrations/0006_reviewer_agents.sql"),
        Some(Step::Fields(&[
            FieldEdit::drop("reviews", "record", &["reviewer"]),
            FieldEdit::drop("reviews", "record", &["started_at"]),
            FieldEdit::drop("reviews", "record", &["waits_for_recovery"]),
            FieldEdit::drop("reviews", "record", &["session"]),
        ])),
    ),
    (7, include_str!("migrations/0007_gate_schema.sql"), None),
    (8, include_str!("migrations/0008_series_reviews.sql"), None),
    (
        9,
        include_str!("migrations/0009_reviews_in_records.sql"),
        Some(Step::Before(records::move_reviews)),
    ),
];

#[cfg(test)]
mod tests;
