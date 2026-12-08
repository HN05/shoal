//! The daemon base's schema: the tables of `shoal-daemon-base` that only
//! its code, which every subsystem runs, and the daemon use, with the
//! migrations that bring an older database to this build's version. They
//! live apart from the rest of the crate so that two changes that each add
//! a migration conflict here.
use shoal_store::schema::{Migration, Schema};

/// The daemon base's schema.
pub static SCHEMA: Schema = Schema {
    name: "daemon-base",
    package: "crates/shoal-daemon-base",
    version: 7,
    floor: 3,
    migrations: MIGRATIONS,
    rebuilds: &[],
    generated: include_str!("migrations/schema.sql"),
    kinds: &[],
    table_references: &[],
};

/// The schemas beside core that the stores of the crate's tests keep.
#[cfg(test)]
pub(crate) const TESTED: shoal_store::Schemas = &[&SCHEMA];

// Append schema changes in version order, each in
// `migrations/<version>_<name>.sql`.
const MIGRATIONS: &[Migration] = &[
    (4, include_str!("migrations/0004_started_spaces.sql"), None),
    (
        5,
        include_str!("migrations/0005_alert_deliveries.sql"),
        None,
    ),
    (
        6,
        include_str!("migrations/0006_no_saved_work_unreadable.sql"),
        None,
    ),
    (
        7,
        include_str!("migrations/0007_run_interruptions.sql"),
        None,
    ),
];

#[cfg(test)]
mod tests;
