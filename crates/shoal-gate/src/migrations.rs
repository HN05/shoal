//! The gate's schema: the tables of `shoal-gate`, with the migrations that
//! bring an older database to this build's version. They live apart from
//! the rest of the subsystem so that two changes that each add a migration
//! conflict here.
use shoal_store::schema::{ABSENT_AT_FLOOR, Migration, Schema};

/// The gate's schema, which the floor release kept in the reviews' schema.
pub static SCHEMA: Schema = Schema {
    name: "gate",
    package: "crates/shoal-gate",
    version: 1,
    floor: ABSENT_AT_FLOOR,
    migrations: MIGRATIONS,
    rebuilds: &[],
    generated: include_str!("migrations/schema.sql"),
    kinds: &[],
    table_references: &[],
};

// Append schema changes in version order, each in
// `migrations/<version>_<name>.sql`.
const MIGRATIONS: &[Migration] = &[(1, include_str!("migrations/0001_gate.sql"), None)];

#[cfg(test)]
mod tests;
