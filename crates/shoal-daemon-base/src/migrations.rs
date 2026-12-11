//! The daemon base's schema: the tables of `shoal-daemon-base` that only
//! its code, which every subsystem runs, and the daemon use, with the
//! migrations that bring an older database to this build's version. They
//! live apart from the rest of the crate so that two changes that each add
//! a migration conflict here.
use shoal_store::schema::{EACH, FieldChange, Migration, RecordEdit, Schema, Step};

use crate::alerts::deliveries::DeliveryKind;
use crate::alerts::numbering::{NumberingKind, UnconfirmedKind};
use crate::alerts::places::SequenceKind;
use crate::alerts::record::KeptKind;
use crate::events::started::StartedKind;
use crate::forge_access::hosts::HostKind;
use crate::run_usage::RunsKind;

mod records;

/// The daemon base's schema.
pub static SCHEMA: Schema = Schema {
    name: "daemon-base",
    package: "crates/shoal-daemon-base",
    version: 14,
    floor: 3,
    migrations: MIGRATIONS,
    rebuilds: &[8],
    generated: include_str!("migrations/schema.sql"),
    kinds: &[
        HostKind::INFO,
        StartedKind::INFO,
        RunsKind::INFO,
        KeptKind::INFO,
        DeliveryKind::INFO,
        SequenceKind::INFO,
        NumberingKind::INFO,
        UnconfirmedKind::INFO,
    ],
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
    (
        8,
        include_str!("migrations/0008_repository_references.sql"),
        None,
    ),
    (
        9,
        include_str!("migrations/0009_forge_hosts_in_records.sql"),
        Some(Step::Before(records::move_forge_hosts)),
    ),
    (
        10,
        include_str!("migrations/0010_started_spaces_in_records.sql"),
        Some(Step::Before(records::move_started_spaces)),
    ),
    (
        11,
        include_str!("migrations/0011_run_usage_in_records.sql"),
        Some(Step::Before(records::move_run_usage)),
    ),
    (
        12,
        include_str!("migrations/0012_alerts_in_records.sql"),
        Some(Step::Before(records::move_alerts)),
    ),
    (
        13,
        include_str!("migrations/0013_claims_in_records.sql"),
        Some(Step::Before(records::move_claims)),
    ),
    (
        14,
        include_str!("migrations/0014_run_curves.sql"),
        Some(Step::Records(&[RecordEdit::Field {
            kind: "run_usage",
            path: &["runs", EACH, "curve"],
            change: FieldChange::Insert(r#"{"step_seconds": 0, "programs": [], "steps": []}"#),
        }])),
    ),
];

#[cfg(test)]
mod tests;
