//! The devices' schema: the record kinds of `shoal-devices`, with the
//! migrations that bring an older database to this build's version. They
//! live apart from the rest of the subsystem so that two changes that each
//! add a migration conflict here.
use shoal_store::schema::{ABSENT_AT_FLOOR, Migration, Schema};

use crate::records::{AccessKind, ClientKind, DeviceKind};

/// The devices' schema.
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

// Append schema changes in version order, each in
// `migrations/<version>_<name>.sql`.
const MIGRATIONS: &[Migration] = &[(1, include_str!("migrations/0001_devices.sql"), None)];

#[cfg(test)]
mod tests;
