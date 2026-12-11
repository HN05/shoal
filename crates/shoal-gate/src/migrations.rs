use shoal_store::schema::{ABSENT_AT_FLOOR, Migration, Schema};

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

const MIGRATIONS: &[Migration] = &[(1, include_str!("migrations/0001_gate.sql"), None)];

#[cfg(test)]
mod tests;
