//! The daemon base's schema: the tables of `shoal-daemon-base` that only
//! its code, which every subsystem runs, and the daemon use, with the
//! migrations that bring an older database to this build's version. They
//! live apart from the rest of the crate so that two changes that each add
//! a migration conflict here.
use shoal_store::schema::{Floor, Migration, Schema};

/// The daemon base's schema, whose version 1 holds what core's migrations
/// made of its tables.
pub static SCHEMA: Schema = Schema {
    name: "daemon-base",
    package: "crates/shoal-daemon-base",
    version: 5,
    floor: Floor::InCore,
    migrations: MIGRATIONS,
    rebuilds: &[3],
    generated: include_str!("migrations/schema.sql"),
    handed_over: &[],
};

/// The schemas beside core that the stores of the crate's tests keep.
#[cfg(test)]
pub(crate) const TESTED: shoal_store::Schemas = &[&SCHEMA];

// Append schema changes in version order, each in
// `migrations/<version>_<name>.sql`, from version 2.
const MIGRATIONS: &[Migration] = &[
    (2, include_str!("migrations/0002_base_records.sql"), None),
    (3, include_str!("migrations/0003_alert_records.sql"), None),
    (4, include_str!("migrations/0004_started_spaces.sql"), None),
    (
        5,
        include_str!("migrations/0005_alert_deliveries.sql"),
        None,
    ),
];

#[cfg(test)]
mod tests;
