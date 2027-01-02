//! The migrations live apart from the rest of the hub so that two changes that each add a migration conflict here.
use shoal_store::schema::{FieldChange, Migration, RecordEdit, Schema, Step};

use crate::alerts::{
    copies::AlertCopyKind,
    sequence::{FreedNumberKind, KeptNumberKind as KeptAlertNumberKind},
};
use crate::app_servers::NonceKind;
use crate::cut_off_jobs::records::HeldJobKind;
use crate::directory::completion_owners::CompletionOwnerKind;
use crate::directory::numbers::{NumberKind, ReservedKind};
use crate::directory::overlaps::records::{DeliveryKind, OverlapKind};
use crate::directory::records::KeptRemovedKind;
use crate::directory::repositories::{RepositoryKind, RepositoryNumberKind};
use crate::directory::space_claims::{RevisionKind, SpaceClaimKind};
use crate::directory::stored::{CopyKind, ListingKind};
use crate::directory::worktrees::{HomeKind, ReplicaKind, SpareKind as WorktreeSpareKind};
use crate::escalation::EscalationKind;
use crate::identity::HubKeyKind;
use crate::known_tree::KnownTree;
use crate::members::record::HubMemberKind;
use crate::membership::MembershipKind;
use crate::numbering::{HubNumberingKind, KeptNumberKind, SpareKind, SpentKind};
use crate::operations::{DirectoryOperations, MachineOperations, MemberOperations};
use crate::others::{
    outlines::OtherOutlineKind,
    records::{OtherRecordKind, OtherSourceKind},
};
use crate::outbox::OutboxKind;
use crate::packages::dark::{BusyKind, LagKind, TriedKind};
use crate::pool::{GoneJobKind, JobBoundKind, PoolClaimKind, PoolKind, PooledJobKind, ReceiptKind};
use crate::presence::SpanKind;
use crate::queue::HeldKind;
use crate::replica::{
    outlines::ReplicaOutlineKind,
    rows::{ReplicaLogKind, ReplicaRowKind, ReplicaSourceKind},
};
use crate::rollouts::record::HubRolloutKind;
use crate::sharing::{agreed::AgreedKind, copies::HubCopyKind};
use crate::value_fetches::FetchKind;

mod kinds;

pub static SCHEMA: Schema = Schema {
    name: "hub",
    package: "crates/shoal-hub",
    version: 56,
    floor: 47,
    migrations: MIGRATIONS,
    rebuilds: &[],
    generated: include_str!("migrations/schema.sql"),
    kinds: &[
        EscalationKind::INFO,
        NonceKind::INFO,
        KnownTree::INFO,
        HeldJobKind::INFO,
        OverlapKind::INFO,
        DeliveryKind::INFO,
        HubCopyKind::INFO,
        AgreedKind::INFO,
        KeptAlertNumberKind::INFO,
        FreedNumberKind::INFO,
        AlertCopyKind::INFO,
        OutboxKind::INFO,
        crate::notices::history::HistoryKind::INFO,
        HubNumberingKind::INFO,
        SpareKind::INFO,
        SpentKind::INFO,
        KeptNumberKind::INFO,
        HubKeyKind::INFO,
        MembershipKind::INFO,
        LagKind::INFO,
        BusyKind::INFO,
        TriedKind::INFO,
        HeldKind::INFO,
        SpanKind::INFO,
        FetchKind::INFO,
        SpaceClaimKind::INFO,
        RevisionKind::INFO,
        MemberOperations::INFO,
        DirectoryOperations::INFO,
        MachineOperations::INFO,
        ListingKind::INFO,
        CopyKind::INFO,
        CompletionOwnerKind::INFO,
        crate::pending_restores::PendingRestoreKind::INFO,
        KeptRemovedKind::INFO,
        HomeKind::INFO,
        WorktreeSpareKind::INFO,
        ReplicaKind::INFO,
        NumberKind::INFO,
        ReservedKind::INFO,
        RepositoryKind::INFO,
        RepositoryNumberKind::INFO,
        PoolKind::INFO,
        ReceiptKind::INFO,
        PoolClaimKind::INFO,
        PooledJobKind::INFO,
        GoneJobKind::INFO,
        JobBoundKind::INFO,
        HubMemberKind::INFO,
        HubRolloutKind::INFO,
        ReplicaRowKind::INFO,
        ReplicaSourceKind::INFO,
        ReplicaLogKind::INFO,
        ReplicaOutlineKind::INFO,
        OtherSourceKind::INFO,
        OtherRecordKind::INFO,
        OtherOutlineKind::INFO,
    ],
};

#[cfg(test)]
pub(crate) const TESTED: shoal_store::Schemas = &[&SCHEMA, &shoal_daemon_base::SCHEMA];

// Append schema changes in version order, each in
// `migrations/<version>_<name>.sql`.
const MIGRATIONS: &[Migration] = &[
    (
        48,
        include_str!("migrations/0048_members_are_machines.sql"),
        Some(Step::Records(&[
            RecordEdit::Rewrite {
                kind: "hub_members",
                rewrite: kinds::revoke_device,
            },
            RecordEdit::Field {
                kind: "hub_members",
                path: &["kind"],
                change: FieldChange::Drop,
            },
        ])),
    ),
    (
        49,
        include_str!("migrations/0049_pool_claim_work.sql"),
        Some(Step::Records(&[RecordEdit::Rewrite {
            kind: "hub_pool_claims",
            rewrite: kinds::claim_work,
        }])),
    ),
    (
        50,
        include_str!("migrations/0050_known_parents.sql"),
        Some(Step::Records(&[RecordEdit::Rewrite {
            kind: "hub_known_tree",
            rewrite: kinds::known_parents,
        }])),
    ),
    (
        51,
        include_str!("migrations/0051_pool_blocker_revision.sql"),
        Some(Step::Records(&[RecordEdit::Field {
            kind: "hub_pool_claims",
            path: &["blocker_revision"],
            change: FieldChange::Insert("0"),
        }])),
    ),
    (
        52,
        include_str!("migrations/0052_stopped_job_handles.sql"),
        Some(Step::Records(&[RecordEdit::Field {
            kind: "hub_ci_job_reruns",
            path: &["handle"],
            change: FieldChange::Insert("null"),
        }])),
    ),
    (
        53,
        include_str!("migrations/0053_held_calls_follow_spaces.sql"),
        Some(Step::Records(&[RecordEdit::Rewrite {
            kind: "hub_queue",
            rewrite: kinds::held_call_bound,
        }])),
    ),
    (
        54,
        include_str!("migrations/0054_cut_off_job_sources.sql"),
        Some(Step::Records(&[RecordEdit::Field {
            kind: "hub_ci_job_reruns",
            path: &["source"],
            change: FieldChange::Insert("null"),
        }])),
    ),
    (
        55,
        include_str!("migrations/0055_job_bound_labels.sql"),
        Some(Step::Records(&[RecordEdit::Discard {
            kind: "hub_pool_job_bounds",
            discards: kinds::lacks_labels,
        }])),
    ),
    (
        56,
        include_str!("migrations/0056_pool_bids_expire.sql"),
        Some(Step::Records(&[RecordEdit::Rewrite {
            kind: "hub_pool_claims",
            rewrite: kinds::expire_bid,
        }])),
    ),
];

#[cfg(test)]
mod tests;
