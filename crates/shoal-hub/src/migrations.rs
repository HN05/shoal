//! The hub's schema: the tables the hub owns, with the migrations that bring
//! an older database to this build's version. They live apart from the rest
//! of the hub so that two changes that each add a migration conflict here.
use shoal_store::schema::{Migration, Schema};

/// The hub's schema.
pub static SCHEMA: Schema = Schema {
    name: "hub",
    package: "crates/shoal-hub",
    version: 24,
    floor: 23,
    migrations: MIGRATIONS,
    rebuilds: &[],
    generated: include_str!("migrations/schema.sql"),
};

/// The schemas beside core that the stores of the hub's tests keep.
#[cfg(test)]
pub(crate) const TESTED: shoal_store::Schemas = &[&SCHEMA, &shoal_daemon_base::SCHEMA];

// Append schema changes in version order, each in
// `migrations/<version>_<name>.sql`.
const MIGRATIONS: &[Migration] = &[(
    24,
    include_str!("migrations/0024_pool_single_record.sql"),
    None,
)];

#[cfg(test)]
mod tests;
