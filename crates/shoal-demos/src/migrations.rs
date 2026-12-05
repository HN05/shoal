//! The demos' schema: the record kinds of `shoal-demos`, with the
//! migrations that bring an older database to this build's version. They
//! live apart from the rest of the subsystem so that two changes that each
//! add a migration conflict here.
use shoal_store::schema::{Migration, Schema, Step};

use crate::records::DemoKind;
use crate::starts::records::StartKind;
use crate::viewers::ViewerKind;

mod records;

/// The demos' schema.
pub static SCHEMA: Schema = Schema {
    name: "demos",
    package: "crates/shoal-demos",
    version: 3,
    floor: 2,
    migrations: MIGRATIONS,
    rebuilds: &[],
    generated: include_str!("migrations/schema.sql"),
    kinds: &[DemoKind::INFO, StartKind::INFO, ViewerKind::INFO],
    table_references: &[],
};

// Append schema changes in version order, each in
// `migrations/<version>_<name>.sql`.
const MIGRATIONS: &[Migration] = &[(
    3,
    include_str!("migrations/0003_demos_in_records.sql"),
    Some(Step::Before(records::move_into_records)),
)];

#[cfg(test)]
mod tests;
