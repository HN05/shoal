//! The migrations live apart from the rest of the subsystem so that two
//! changes that each add a migration conflict here.
use shoal_store::schema::{Migration, Schema};

use crate::contributions::GraceKind;
use crate::operations::RepositoryOperations;

pub static SCHEMA: Schema = Schema {
    name: "repositories",
    package: "crates/shoal-repositories",
    version: 4,
    floor: 4,
    migrations: MIGRATIONS,
    rebuilds: &[],
    generated: include_str!("migrations/schema.sql"),
    kinds: &[GraceKind::INFO, RepositoryOperations::INFO],
};

#[cfg(test)]
pub(crate) const TESTED: shoal_store::Schemas = &[&SCHEMA, &shoal_daemon_base::SCHEMA];

// Append schema changes in version order, each in
// `migrations/<version>_<name>.sql`.
const MIGRATIONS: &[Migration] = &[];

#[cfg(test)]
mod tests;
