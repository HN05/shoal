//! The migrations live apart from the rest of the subsystem so that two
//! changes that each add a migration conflict here.
use shoal_store::schema::{Migration, Schema};

use crate::containers::records::ProjectKind;
use crate::ports::records::PortKind;
use crate::resources::records::{LeaseKind, PoolKind};
use crate::sim::{audit::records::CleanRequestKind, records::SimulatorKind};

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

#[cfg(test)]
pub(crate) const TESTED: shoal_store::Schemas = &[&SCHEMA, &shoal_daemon_base::SCHEMA];

const MIGRATIONS: &[Migration] = &[];

#[cfg(test)]
mod tests;
