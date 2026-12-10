//! The usage schema, which holds no tables yet: its records are the change
//! log's usage class, which core's tables keep.
use shoal_store::schema::{ABSENT_AT_FLOOR, Migration, Schema};

/// The usage schema.
pub static SCHEMA: Schema = Schema {
    name: "usage",
    package: "crates/shoal-usage",
    version: 0,
    floor: ABSENT_AT_FLOOR,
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
