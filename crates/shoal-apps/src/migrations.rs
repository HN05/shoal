//! The apps' schema: the tables of `shoal-apps`, with the migrations that
//! bring an older database to this build's version. They live apart from the
//! rest of the subsystem so that two changes that each add a migration
//! conflict here.
use shoal_store::schema::{Migration, Schema};

/// The apps' schema.
pub static SCHEMA: Schema = Schema {
    name: "apps",
    package: "crates/shoal-apps",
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
