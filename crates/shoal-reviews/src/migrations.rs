//! The migrations live apart from the rest of the subsystem so that two
//! changes that each add a migration conflict here.
use shoal_store::schema::{Migration, RecordEdit, Schema, Step};

use crate::influences::InfluencesKind;
use crate::store::{records::ReviewKind, reopens::ReopenKind};

mod numbers;
mod records;

pub static SCHEMA: Schema = Schema {
    name: "reviews",
    package: "crates/shoal-reviews",
    version: 10,
    floor: 7,
    migrations: MIGRATIONS,
    rebuilds: &[],
    generated: include_str!("migrations/schema.sql"),
    kinds: &[InfluencesKind::INFO, ReviewKind::INFO, ReopenKind::INFO],
};

const MIGRATIONS: &[Migration] = &[
    (8, include_str!("migrations/0008_series_reviews.sql"), None),
    (
        9,
        include_str!("migrations/0009_reviews_in_records.sql"),
        Some(Step::Before(records::move_reviews)),
    ),
    (
        10,
        include_str!("migrations/0010_review_numbers.sql"),
        Some(Step::Records(&[RecordEdit::Derive {
            kind: "reviews",
            derive: numbers::derive,
        }])),
    ),
];

#[cfg(test)]
mod tests;
