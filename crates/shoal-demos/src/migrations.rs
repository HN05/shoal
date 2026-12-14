//! The demos' schema: the record kinds of `shoal-demos`, with the
//! migrations that bring an older database to this build's version. They
//! live apart from the rest of the subsystem so that two changes that each
//! add a migration conflict here.
use shoal_store::schema::{Migration, Schema};

use crate::records::DemoKind;
use crate::starts::records::StartKind;
use crate::viewers::ViewerKind;

/// The demos' schema.
pub static SCHEMA: Schema = Schema {
    name: "demos",
    package: "crates/shoal-demos",
    version: 3,
    floor: 3,
    migrations: MIGRATIONS,
    rebuilds: &[],
    generated: include_str!("migrations/schema.sql"),
    kinds: &[DemoKind::INFO, StartKind::INFO, ViewerKind::INFO],
};

// Append schema changes in version order, each in
// `migrations/<version>_<name>.sql`.
const MIGRATIONS: &[Migration] = &[];

#[cfg(test)]
mod tests;
