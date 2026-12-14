//! The runner's schema: the record kinds of `shoal-runner`, and its tables
//! that only it and the daemon use, with the migrations that bring an older database to this
//! build's version. They live apart from the rest of the subsystem so that
//! two changes that each add a migration conflict here.
use shoal_store::schema::{FieldChange, FieldEdit, Migration, RecordEdit, Schema, Step};

use crate::jobs::claimed::records::ClaimKind;
use crate::jobs::containers::records::ContainerJobKind;
use crate::jobs::passed_over::PassedJobKind;
use crate::jobs::registration::records::RegistrationKind;
use crate::jobs::reruns::records::StoppedJobKind;
use crate::triggers::state::{consumptions::TakenKind, records as runs};
use crate::triggers::unowned::clock::ClockKind;

mod records;

/// The runner's schema.
pub static SCHEMA: Schema = Schema {
    name: "runner",
    package: "crates/shoal-runner",
    version: 20,
    floor: 5,
    migrations: MIGRATIONS,
    rebuilds: &[],
    generated: include_str!("migrations/schema.sql"),
    kinds: &[
        runs::StateKind::INFO,
        runs::RunKind::INFO,
        runs::KeyKind::INFO,
        runs::SubjectKind::INFO,
        ClockKind::INFO,
        TakenKind::INFO,
        RegistrationKind::INFO,
        StoppedJobKind::INFO,
        PassedJobKind::INFO,
        ClaimKind::INFO,
        ContainerJobKind::INFO,
    ],
};

/// The schemas beside core that the stores of the subsystem's tests keep.
#[cfg(test)]
pub(crate) const TESTED: shoal_store::Schemas = &[&SCHEMA, &shoal_daemon_base::SCHEMA];

// Append schema changes in version order, each in
// `migrations/<version>_<name>.sql`.
const MIGRATIONS: &[Migration] = &[
    (
        6,
        include_str!("migrations/0006_launches_without_pool_roles.sql"),
        Some(Step::Fields(&[FieldEdit::drop(
            "trigger_runs",
            "launch",
            &["launch", "pooled"],
        )])),
    ),
    (
        7,
        include_str!("migrations/0007_trigger_subjects.sql"),
        None,
    ),
    (
        8,
        include_str!("migrations/0008_trigger_run_items.sql"),
        Some(Step::Fields(&[FieldEdit::rename(
            "trigger_runs",
            "record",
            &["issue"],
            "item",
        )])),
    ),
    (
        9,
        include_str!("migrations/0009_trigger_consumptions.sql"),
        None,
    ),
    (
        10,
        include_str!("migrations/0010_claim_stops.sql"),
        Some(Step::Fields(&[FieldEdit::rename(
            "ci_job_claims",
            "record",
            &["cut_short"],
            "stop",
        )])),
    ),
    (
        11,
        include_str!("migrations/0011_skip_queue_permission.sql"),
        Some(Step::Fields(&[FieldEdit::rename(
            "trigger_runs",
            "launch",
            &["launch", "permissions", "limits"],
            "skip_queue",
        )])),
    ),
    (
        12,
        include_str!("migrations/0012_triggers_in_records.sql"),
        Some(Step::Before(records::move_triggers)),
    ),
    (
        13,
        include_str!("migrations/0013_runners_in_records.sql"),
        Some(Step::Before(records::move_registrations)),
    ),
    (
        14,
        include_str!("migrations/0014_reruns_in_records.sql"),
        Some(Step::Before(records::move_stopped_jobs)),
    ),
    (
        15,
        include_str!("migrations/0015_passed_jobs_in_records.sql"),
        Some(Step::Before(records::move_passed_jobs)),
    ),
    (
        16,
        include_str!("migrations/0016_claims_in_records.sql"),
        Some(Step::Before(records::move_claims)),
    ),
    (
        17,
        include_str!("migrations/0017_trigger_firings.sql"),
        Some(Step::Records(&[RecordEdit::Field {
            kind: "trigger_runs",
            path: &["launch", "launch", "forwarded", "source", "firing"],
            change: FieldChange::Copy("name"),
        }])),
    ),
    (
        18,
        include_str!("migrations/0018_launches_without_setup.sql"),
        Some(Step::Records(&[RecordEdit::Field {
            kind: "trigger_runs",
            path: &["launch", "launch", "setup"],
            change: FieldChange::Drop,
        }])),
    ),
    (
        19,
        include_str!("migrations/0019_claim_curves.sql"),
        Some(Step::Records(&[RecordEdit::Field {
            kind: "ci_job_claims",
            path: &["curve"],
            change: FieldChange::Insert(r#"{"step_seconds": 10, "steps": [], "read_ms": 0}"#),
        }])),
    ),
    (
        20,
        include_str!("migrations/0020_pool_blocker_edits.sql"),
        Some(Step::Records(&[RecordEdit::Field {
            kind: "trigger_runs",
            path: &["launch", "launch", "pooled", "edits"],
            change: FieldChange::Insert(
                r#"{"revision": 0, "reasons": {}, "ignored_dependencies": []}"#,
            ),
        }])),
    ),
];

#[cfg(test)]
mod tests;
