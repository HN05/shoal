//! The migrations live apart from the rest of the subsystem so that two changes
//! that each add a migration conflict here.
use shoal_store::schema::{EACH, FieldChange, Migration, RecordEdit, Schema, Step};

use crate::actions_cache::EndpointKind;

use crate::jobs::claimed::records::ClaimKind;
use crate::jobs::containers::records::ContainerJobKind;
use crate::jobs::passed_over::PassedJobKind;
use crate::jobs::registration::records::RegistrationKind;
use crate::jobs::reruns::records::StoppedJobKind;
use crate::triggers::state::{consumptions::TakenKind, deliveries::DeliveryKind, records as runs};
use crate::triggers::unowned::clock::ClockKind;

pub static SCHEMA: Schema = Schema {
    name: "runner",
    package: "crates/shoal-runner",
    version: 26,
    floor: 16,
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
        DeliveryKind::INFO,
        RegistrationKind::INFO,
        StoppedJobKind::INFO,
        PassedJobKind::INFO,
        ClaimKind::INFO,
        ContainerJobKind::INFO,
        EndpointKind::INFO,
    ],
};

#[cfg(test)]
pub(crate) const TESTED: shoal_store::Schemas = &[&SCHEMA, &shoal_daemon_base::SCHEMA];

const MIGRATIONS: &[Migration] = &[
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
    (
        21,
        include_str!("migrations/0021_stopped_job_handles.sql"),
        Some(Step::Records(&[RecordEdit::Field {
            kind: "ci_job_reruns",
            path: &["handle"],
            change: FieldChange::Insert("null"),
        }])),
    ),
    (
        22,
        include_str!("migrations/0022_claim_curve_fifo_use.sql"),
        Some(Step::Records(&[RecordEdit::Field {
            kind: "ci_job_claims",
            path: &["curve", "steps", EACH, "fifo"],
            change: FieldChange::Insert(r#""unknown""#),
        }])),
    ),
    (
        23,
        include_str!("migrations/0023_claim_admissions.sql"),
        Some(Step::Records(&[
            RecordEdit::Field {
                kind: "ci_job_claims",
                path: &["may_use"],
                change: FieldChange::Insert("null"),
            },
            RecordEdit::Field {
                kind: "ci_job_claims",
                path: &["band"],
                change: FieldChange::Insert("null"),
            },
        ])),
    ),
    (
        24,
        include_str!("migrations/0024_claim_spaces.sql"),
        Some(Step::Records(&[
            space_named("ci_job_claims"),
            space_named("ci_container_jobs"),
        ])),
    ),
    (
        25,
        include_str!("migrations/0025_no_user_holds.sql"),
        Some(Step::Records(&[RecordEdit::Field {
            kind: "trigger_runs",
            path: &["launch", "launch", "permissions", "user_holds"],
            change: FieldChange::Drop,
        }])),
    ),
    (
        26,
        include_str!("migrations/0026_stopped_job_sources.sql"),
        Some(Step::Records(&[RecordEdit::Field {
            kind: "ci_job_reruns",
            path: &["source"],
            change: FieldChange::Insert("null"),
        }])),
    ),
];

const fn space_named(kind: &'static str) -> RecordEdit {
    let change = FieldChange::Rename("space_id");
    RecordEdit::Field {
        kind,
        path: &["workspace_id"],
        change,
    }
}

#[cfg(test)]
mod tests;
