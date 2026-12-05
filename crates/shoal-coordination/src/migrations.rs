//! The coordination schema: the tables of `shoal-coordination` that only it,
//! `shoal-spaces` and the daemon use, with the migrations that bring an
//! older database to this build's version. They live apart from the rest of
//! the subsystem so that two changes that each add a migration conflict
//! here.
use shoal_store::schema::{Migration, Schema};

/// The coordination schema.
pub static SCHEMA: Schema = Schema {
    name: "coordination",
    package: "crates/shoal-coordination",
    version: 8,
    floor: 8,
    migrations: MIGRATIONS,
    rebuilds: &[],
    generated: include_str!("migrations/schema.sql"),
};

/// The schemas beside core that the stores of the subsystem's tests keep.
#[cfg(test)]
pub(crate) const TESTED: shoal_store::Schemas = &[&SCHEMA, &shoal_daemon_base::SCHEMA];

// Append schema changes in version order, each in
// `migrations/<version>_<name>.sql`.
const MIGRATIONS: &[Migration] = &[];

#[cfg(test)]
mod tests;
