//! The links' schema: the tables of `shoal-links` that only it and the
//! daemon use, with the migrations that bring an older database to this
//! build's version. They live apart from the rest of the subsystem so that
//! two changes that each add a migration conflict here.
use shoal_store::schema::{Floor, Migration, Schema, Step};

mod reported_errors;

/// The links' schema, whose version 1 holds what core's migrations made of
/// its tables.
pub static SCHEMA: Schema = Schema {
    name: "links",
    package: "crates/shoal-links",
    version: 4,
    floor: Floor::InCore,
    migrations: MIGRATIONS,
    rebuilds: &[],
    generated: include_str!("migrations/schema.sql"),
    handed_over: &[],
    kinds: &[],
    table_references: &[],
};

/// The schemas beside core that the stores of the subsystem's tests keep.
#[cfg(test)]
pub(crate) const TESTED: shoal_store::Schemas = &[&SCHEMA, &shoal_daemon_base::SCHEMA];

// Append schema changes in version order, each in
// `migrations/<version>_<name>.sql`, from version 2.
const MIGRATIONS: &[Migration] = &[
    (
        2,
        include_str!("migrations/0002_merge_and_title_records.sql"),
        None,
    ),
    (
        3,
        include_str!("migrations/0003_space_link_details.sql"),
        None,
    ),
    (
        4,
        include_str!("migrations/0004_reported_errors.sql"),
        Some(Step::Before(reported_errors::drop_unnamed)),
    ),
];

#[cfg(test)]
mod tests;
