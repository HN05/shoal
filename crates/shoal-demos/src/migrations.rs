//! The demos' schema: the tables of `shoal-demos` but `demos`, which core
//! keeps for its triggers, with the migrations that bring an older database
//! to this build's version. They live apart from the rest of the subsystem
//! so that two changes that each add a migration conflict here.
use shoal_store::schema::{Floor, Migration, Schema};

/// The demos' schema, whose version 1 holds what core's migrations made of
/// its tables.
pub static SCHEMA: Schema = Schema {
    name: "demos",
    package: "crates/shoal-demos",
    version: 2,
    floor: Floor::InCore,
    migrations: MIGRATIONS,
    rebuilds: &[],
    generated: include_str!("migrations/schema.sql"),
    handed_over: &[],
    kinds: &[],
    table_references: &[],
};

// Append schema changes in version order, each in
// `migrations/<version>_<name>.sql`, from version 2.
const MIGRATIONS: &[Migration] = &[(2, include_str!("migrations/0002_viewer_records.sql"), None)];

#[cfg(test)]
mod tests;
