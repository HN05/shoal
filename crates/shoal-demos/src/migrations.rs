//! The demos' schema: the record kinds of `shoal-demos`, with the
//! migrations that bring an older database to this build's version. They live apart from the rest of the subsystem
//! so that two changes that each add a migration conflict here.
use shoal_store::schema::{Floor, Migration, Schema, Step};

use crate::records::DemoKind;
use crate::starts::records::StartKind;
use crate::viewers::ViewerKind;

mod records;

/// The demos' schema, whose version 1 holds what core's migrations made of
/// its tables.
pub static SCHEMA: Schema = Schema {
    name: "demos",
    package: "crates/shoal-demos",
    version: 3,
    floor: Floor::InCore,
    migrations: MIGRATIONS,
    rebuilds: &[],
    generated: include_str!("migrations/schema.sql"),
    handed_over: &[],
    kinds: &[DemoKind::INFO, StartKind::INFO, ViewerKind::INFO],
    table_references: &[],
};

// Append schema changes in version order, each in
// `migrations/<version>_<name>.sql`, from version 2.
const MIGRATIONS: &[Migration] = &[
    (2, include_str!("migrations/0002_viewer_records.sql"), None),
    (
        3,
        include_str!("migrations/0003_demos_in_records.sql"),
        Some(Step::Before(records::move_into_records)),
    ),
];

#[cfg(test)]
mod tests;
