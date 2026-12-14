//! The leases' schema: the record kinds of `shoal-leases`, and its tables
//! that only it and the daemon use, with the migrations that bring an older
//! database to this build's version. They live apart from the rest of the subsystem so
//! that two changes that each add a migration conflict here.
use shoal_store::schema::{Migration, Schema};

use crate::containers::records::ProjectKind;
use crate::ports::records::PortKind;
use crate::resources::records::{LeaseKind, PoolKind};
use crate::sim::{audit::records::CleanRequestKind, records::SimulatorKind};

/// The leases' schema.
pub static SCHEMA: Schema = Schema {
    name: "leases",
    package: "crates/shoal-leases",
    version: 6,
    floor: 6,
    migrations: MIGRATIONS,
    rebuilds: &[],
    generated: include_str!("migrations/schema.sql"),
    kinds: &[
        PortKind::INFO,
        PoolKind::INFO,
        LeaseKind::INFO,
        SimulatorKind::INFO,
        CleanRequestKind::INFO,
        ProjectKind::INFO,
    ],
};

/// The schemas beside core that the stores of the subsystem's tests keep.
#[cfg(test)]
pub(crate) const TESTED: shoal_store::Schemas = &[&SCHEMA, &shoal_daemon_base::SCHEMA];

// Append schema changes in version order, each in
// `migrations/<version>_<name>.sql`.
const MIGRATIONS: &[Migration] = &[];

#[cfg(test)]
mod tests;
