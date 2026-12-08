//! The coordination schema: the record kinds and tables of
//! `shoal-coordination` that only it, `shoal-spaces` and the daemon use,
//! with the migrations that bring an older database to this build's
//! version. They live apart from the rest of the subsystem so that two
//! changes that each add a migration conflict here.
use shoal_store::schema::{Migration, Schema, Step};

use crate::edits::baselines::{BaseKind, CommandKind, EditReportKind};
use crate::edits::records::NumberingKind;
use crate::scope::tokens::ScopeKind;

mod edits_in_log;
mod moved;
mod scopes_in_records;

/// The coordination schema.
pub static SCHEMA: Schema = Schema {
    name: "coordination",
    package: "crates/shoal-coordination",
    version: 12,
    floor: 8,
    migrations: MIGRATIONS,
    rebuilds: &[],
    generated: include_str!("migrations/schema.sql"),
    kinds: &[
        ScopeKind::INFO,
        NumberingKind::INFO,
        BaseKind::INFO,
        CommandKind::INFO,
        EditReportKind::INFO,
    ],
    table_references: &[],
};

/// The schemas beside core that the stores of the subsystem's tests keep.
#[cfg(test)]
pub(crate) const TESTED: shoal_store::Schemas = &[&SCHEMA, &shoal_daemon_base::SCHEMA];

// Append schema changes in version order, each in
// `migrations/<version>_<name>.sql`.
const MIGRATIONS: &[Migration] = &[
    (
        9,
        include_str!("migrations/0009_edits_in_log.sql"),
        Some(Step::After(edits_in_log::move_edits)),
    ),
    (
        10,
        include_str!("migrations/0010_drop_space_changes.sql"),
        None,
    ),
    (
        11,
        include_str!("migrations/0011_stranded_findings.sql"),
        None,
    ),
    (
        12,
        include_str!("migrations/0012_scopes_in_records.sql"),
        Some(Step::Before(scopes_in_records::move_into_records)),
    ),
];

#[cfg(test)]
mod tests;
