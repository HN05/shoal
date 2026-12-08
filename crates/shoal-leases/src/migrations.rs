//! The leases' schema: the record kinds of `shoal-leases`, and its tables
//! that only it and the daemon use, with the migrations that bring an older
//! database to this build's version. They live apart from the rest of the subsystem so
//! that two changes that each add a migration conflict here.
use shoal_store::schema::{Migration, Schema, Step};

use crate::ports::records::PortKind;

mod records;

/// The leases' schema.
pub static SCHEMA: Schema = Schema {
    name: "leases",
    package: "crates/shoal-leases",
    version: 4,
    floor: 2,
    migrations: MIGRATIONS,
    rebuilds: &[],
    generated: include_str!("migrations/schema.sql"),
    kinds: &[PortKind::INFO],
    table_references: &[],
};

/// The schemas beside core that the stores of the subsystem's tests keep.
#[cfg(test)]
pub(crate) const TESTED: shoal_store::Schemas = &[&SCHEMA, &shoal_daemon_base::SCHEMA];

// Append schema changes in version order, each in
// `migrations/<version>_<name>.sql`.
const MIGRATIONS: &[Migration] = &[
    (
        3,
        include_str!("migrations/0003_stopping_containers.sql"),
        None,
    ),
    (
        4,
        include_str!("migrations/0004_ports_in_records.sql"),
        Some(Step::Before(records::move_ports)),
    ),
];

#[cfg(test)]
mod tests;
