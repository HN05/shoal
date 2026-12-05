//! The demos' schema: the tables of `shoal-demos` but `demos`, which core
//! keeps for its triggers, with the migrations that bring an older database
//! to this build's version. They live apart from the rest of the subsystem
//! so that two changes that each add a migration conflict here.
use shoal_store::schema::{Migration, Schema};

/// The demos' schema.
pub static SCHEMA: Schema = Schema {
    name: "demos",
    package: "crates/shoal-demos",
    version: 2,
    floor: 2,
    migrations: MIGRATIONS,
    rebuilds: &[],
    generated: include_str!("migrations/schema.sql"),
    kinds: &[],
    table_references: &[],
};

// Append schema changes in version order, each in
// `migrations/<version>_<name>.sql`.
const MIGRATIONS: &[Migration] = &[];

#[cfg(test)]
mod tests;
