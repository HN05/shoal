use shoal_store::schema::{ABSENT_AT_FLOOR, Migration, Schema};

use crate::records::{AccessKind, ClientKind, DeviceKind};

pub static SCHEMA: Schema = Schema {
    name: "devices",
    package: "crates/shoal-devices",
    version: 1,
    floor: ABSENT_AT_FLOOR,
    migrations: MIGRATIONS,
    rebuilds: &[],
    generated: include_str!("migrations/schema.sql"),
    kinds: &[ClientKind::INFO, DeviceKind::INFO, AccessKind::INFO],
    table_references: &[],
};

const MIGRATIONS: &[Migration] = &[(1, include_str!("migrations/0001_devices.sql"), None)];

#[cfg(test)]
mod tests;
