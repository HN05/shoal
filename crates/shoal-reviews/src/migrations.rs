//! The reviews' schema: the tables of `shoal-reviews`, with the migrations
//! that bring an older database to this build's version. They live apart
//! from the rest of the subsystem so that two changes that each add a
//! migration conflict here.
use shoal_store::schema::{Floor, Migration, Schema};

/// The reviews' schema, whose version 1 holds what core's migrations made of
/// its tables.
pub static SCHEMA: Schema = Schema {
    name: "reviews",
    package: "crates/shoal-reviews",
    version: 5,
    floor: Floor::InCore,
    migrations: MIGRATIONS,
    rebuilds: &[4, 5],
    generated: include_str!("migrations/schema.sql"),
    handed_over: &[],
};

// Append schema changes in version order, each in
// `migrations/<version>_<name>.sql`, from version 2.
const MIGRATIONS: &[Migration] = &[
    (2, include_str!("migrations/0002_gate_records.sql"), None),
    (3, include_str!("migrations/0003_reopen_records.sql"), None),
    (4, include_str!("migrations/0004_review_records.sql"), None),
    (5, include_str!("migrations/0005_review_failures.sql"), None),
];

#[cfg(test)]
mod tests;
