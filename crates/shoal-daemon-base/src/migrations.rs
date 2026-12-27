//! The daemon base's schema: the tables of `shoal-daemon-base` that only
//! its code, which every subsystem runs, and the daemon use, with the
//! migrations that bring an older database to this build's version. They
//! live apart from the rest of the crate so that two changes that each add
//! a migration conflict here.
use shoal_store::schema::{EACH, FieldChange, Migration, RecordEdit, Schema, Step};

use crate::alerts::deliveries::DeliveryKind;
use crate::alerts::numbering::{NumberingKind, UnconfirmedKind};
use crate::alerts::places::SequenceKind;
use crate::alerts::receipts::ReceiptKind;
use crate::alerts::record::KeptKind;
use crate::alerts::withdrawn_copies::WithdrawnCopyKind;
use crate::conditions::OngoingKind;
use crate::events::started::StartedKind;
use crate::forge_access::hosts::HostKind;
use crate::run_usage::RunsKind;

mod alert_receipts;
mod ci_labels;
mod curve_fifo;
mod records;
mod seed_builds;

/// The daemon base's schema.
pub static SCHEMA: Schema = Schema {
    name: "daemon-base",
    package: "crates/shoal-daemon-base",
    version: 24,
    floor: 12,
    migrations: MIGRATIONS,
    rebuilds: &[],
    generated: include_str!("migrations/schema.sql"),
    kinds: &[
        HostKind::INFO,
        StartedKind::INFO,
        RunsKind::INFO,
        // Before the alerts, whose migration drops what the receipts are
        // derived from.
        ReceiptKind::INFO,
        KeptKind::INFO,
        DeliveryKind::INFO,
        WithdrawnCopyKind::INFO,
        SequenceKind::INFO,
        NumberingKind::INFO,
        UnconfirmedKind::INFO,
        OngoingKind::INFO,
    ],
};

/// The schemas beside core that the stores of the crate's tests keep.
#[cfg(test)]
pub(crate) const TESTED: shoal_store::Schemas = &[&SCHEMA];

// Append schema changes in version order, each in
// `migrations/<version>_<name>.sql`.
const MIGRATIONS: &[Migration] = &[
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
    (
        15,
        include_str!("migrations/0015_curve_fifo_use.sql"),
        Some(Step::Records(&[RecordEdit::Rewrite {
            kind: "run_usage",
            rewrite: curve_fifo::unknown_in_each_step,
        }])),
    ),
    (
        16,
        include_str!("migrations/0016_run_interruptions.sql"),
        Some(Step::Records(&[
            RecordEdit::Field {
                kind: "run_usage",
                path: &["runs", EACH, "after_stop"],
                change: FieldChange::Insert("false"),
            },
            RecordEdit::Field {
                kind: "run_usage",
                path: &["runs", EACH, "failed"],
                change: FieldChange::Insert("false"),
            },
        ])),
    ),
    (
        17,
        include_str!("migrations/0017_run_shortfalls.sql"),
        Some(Step::Records(&[RecordEdit::Field {
            kind: "run_usage",
            path: &["runs", EACH, "shortfall"],
            change: FieldChange::Insert("null"),
        }])),
    ),
    (
        18,
        include_str!("migrations/0018_run_requests.sql"),
        Some(Step::Records(&[RecordEdit::Field {
            kind: "run_usage",
            path: &["runs", EACH, "request"],
            change: FieldChange::Insert("null"),
        }])),
    ),
    (
        19,
        include_str!("migrations/0019_seed_builds_by_cache.sql"),
        Some(Step::Before(seed_builds::forget_repository_seed_builds)),
    ),
    (
        20,
        include_str!("migrations/0020_run_lessons.sql"),
        Some(Step::Records(&[RecordEdit::Field {
            kind: "run_usage",
            path: &["runs", EACH, "lesson"],
            change: FieldChange::Insert("null"),
        }])),
    ),
    (
        21,
        include_str!("migrations/0021_run_arguments.sql"),
        Some(Step::Records(&[RecordEdit::Field {
            kind: "run_usage",
            path: &["runs", EACH, "arguments"],
            change: FieldChange::Insert("null"),
        }])),
    ),
    (
        22,
        include_str!("migrations/0022_machine_conditions.sql"),
        None,
    ),
    (
        23,
        include_str!("migrations/0023_alert_receipts.sql"),
        Some(Step::Records(&[
            RecordEdit::Derive {
                kind: "alert_receipts",
                derive: alert_receipts::receipts,
            },
            RecordEdit::Derive {
                kind: "alerts",
                derive: alert_receipts::alerts_without_recipients,
            },
        ])),
    ),
    (
        24,
        include_str!("migrations/0024_ci_run_labels.sql"),
        Some(Step::Records(&[RecordEdit::Discard {
            kind: "run_usage",
            discards: ci_labels::lacks_labels,
        }])),
    ),
];

#[cfg(test)]
mod tests;
