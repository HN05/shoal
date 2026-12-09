//! The daemon base's schema: the tables of `shoal-daemon-base` that only
//! its code, which every subsystem runs, and the daemon use, with the
//! migrations that bring an older database to this build's version. They
//! live apart from the rest of the crate so that two changes that each add
//! a migration conflict here.
use shoal_store::kinds::OnRemove::Cascade;
use shoal_store::repositories::table_reference;
use shoal_store::schema::{Migration, Schema, TableReference};

/// The daemon base's schema.
pub static SCHEMA: Schema = Schema {
    name: "daemon-base",
    package: "crates/shoal-daemon-base",
    version: 8,
    floor: 3,
    migrations: MIGRATIONS,
    rebuilds: &[8],
    generated: include_str!("migrations/schema.sql"),
    kinds: &[],
    table_references: TABLE_REFERENCES,
};

/// The schemas beside core that the stores of the crate's tests keep.
#[cfg(test)]
pub(crate) const TESTED: shoal_store::Schemas = &[&SCHEMA];

/// The columns of the schema's tables that name a repository's record.
const TABLE_REFERENCES: &[TableReference] =
    &[table_reference("run_usage", "repository_id", Cascade)];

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
    (
        8,
        include_str!("migrations/0008_repository_references.sql"),
        None,
    ),
];

#[cfg(test)]
mod tests;
