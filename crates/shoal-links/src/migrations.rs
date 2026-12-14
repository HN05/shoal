//! The links' schema: the record kinds of `shoal-links`, with the
//! migrations that bring an older database to this build's version. They
//! live apart from the rest of the subsystem so that two changes that each
//! add a migration conflict here.
use shoal_store::schema::{Migration, RecordEdit, Schema, Step};

use crate::issue::{
    agents::AgentIssueKind, assignees::AssignmentKind, details::IssueKind, pooled::PooledIssueKind,
};
use crate::operations::LinkOperations;
use crate::pr::{record::RegistrationsKind, titles::TitleKind};
use crate::records::items::RecordedKind;
use crate::wait::merge_lookups::LookupKind;
use crate::wait::records::{CursorKind, ObservedKind, PendingKind};

mod failure_times;
mod links_in_records;

/// The links' schema.
pub static SCHEMA: Schema = Schema {
    name: "links",
    package: "crates/shoal-links",
    version: 6,
    floor: 4,
    migrations: MIGRATIONS,
    rebuilds: &[],
    generated: include_str!("migrations/schema.sql"),
    kinds: &[
        RegistrationsKind::INFO,
        TitleKind::INFO,
        IssueKind::INFO,
        AssignmentKind::INFO,
        AgentIssueKind::INFO,
        PooledIssueKind::INFO,
        RecordedKind::INFO,
        CursorKind::INFO,
        PendingKind::INFO,
        crate::assignment::pending::PendingAssignments::INFO,
        ObservedKind::INFO,
        LookupKind::INFO,
        LinkOperations::INFO,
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
        5,
        include_str!("migrations/0005_links_in_records.sql"),
        Some(Step::Before(links_in_records::move_into_records)),
    ),
    (
        6,
        include_str!("migrations/0006_failure_times.sql"),
        Some(Step::Records(&[
            RecordEdit::Rewrite {
                kind: "pr_activity",
                rewrite: failure_times::keep_failure_times,
            },
            RecordEdit::Rewrite {
                kind: "space_item_activity",
                rewrite: failure_times::keep_failure_times,
            },
        ])),
    ),
];

#[cfg(test)]
mod tests;
