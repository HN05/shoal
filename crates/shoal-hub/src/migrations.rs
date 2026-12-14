//! The migrations live apart from the rest of the hub so that two changes that each add a migration conflict here.
use shoal_store::schema::{FieldChange, FieldEdit, Migration, RecordEdit, Schema, Step};

use crate::alerts::{
    copies::AlertCopyKind,
    sequence::{FreedNumberKind, KeptNumberKind as KeptAlertNumberKind},
};
use crate::app_servers::NonceKind;
use crate::cut_off_jobs::records::HeldJobKind;
use crate::directory::numbers::{NumberKind, ReservedKind};
use crate::directory::overlaps::records::{DeliveryKind, OverlapKind};
use crate::directory::records::KeptRemovedKind;
use crate::directory::repositories::{RepositoryKind, RepositoryNumberKind};
use crate::directory::space_claims::{RevisionKind, SpaceClaimKind};
use crate::directory::stored::{CopyKind, ListingKind};
use crate::escalation::EscalationKind;
use crate::identity::HubKeyKind;
use crate::known_tree::KnownTree;
use crate::members::record::HubMemberKind;
use crate::membership::MembershipKind;
use crate::numbering::{HubNumberingKind, KeptNumberKind, SpareKind, SpentKind};
use crate::operations::{DirectoryOperations, MachineOperations, MemberOperations};
use crate::packages::dark::{BusyKind, LagKind, TriedKind};
use crate::pool::{GoneJobKind, JobBoundKind, PoolClaimKind, PoolKind, PooledJobKind, ReceiptKind};
use crate::presence::SpanKind;
use crate::queue::HeldKind;
use crate::rollouts::record::HubRolloutKind;
use crate::sharing::{agreed::AgreedKind, copies::HubCopyKind};
use crate::telling::OutboxKind;
use crate::value_fetches::FetchKind;

mod kinds;
mod records;

pub static SCHEMA: Schema = Schema {
    name: "hub",
    package: "crates/shoal-hub",
    version: 51,
    floor: 23,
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
        KeptRemovedKind::INFO,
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
    ],
};

#[cfg(test)]
pub(crate) const TESTED: shoal_store::Schemas = &[&SCHEMA, &shoal_daemon_base::SCHEMA];

// Append schema changes in version order, each in
// `migrations/<version>_<name>.sql`.
const MIGRATIONS: &[Migration] = &[
    (
        24,
        include_str!("migrations/0024_pool_single_record.sql"),
        None,
    ),
    (
        25,
        include_str!("migrations/0025_space_reads.sql"),
        Some(Step::Fields(&[
            FieldEdit::drop("hub_machine_operations", "record", &["within"]),
            FieldEdit::drop("hub_machine_operations", "record", &["destination"]),
            FieldEdit::drop("hub_directory_operations", "record", &["within"]),
        ])),
    ),
    (
        26,
        include_str!("migrations/0026_overlap_found_at.sql"),
        None,
    ),
    (
        27,
        include_str!("migrations/0027_space_claim_records.sql"),
        None,
    ),
    (
        28,
        include_str!("migrations/0028_repository_numbers.sql"),
        None,
    ),
    (29, include_str!("migrations/0029_pool_jobs.sql"), None),
    (
        30,
        include_str!("migrations/0030_job_claim_steps.sql"),
        None,
    ),
    (31, include_str!("migrations/0031_pool_bids.sql"), None),
    (
        32,
        include_str!("migrations/0032_leaves_in_records.sql"),
        Some(Step::Before(records::move_leaves)),
    ),
    (
        33,
        include_str!("migrations/0033_overlaps_in_records.sql"),
        Some(Step::Before(records::move_overlaps)),
    ),
    (
        34,
        include_str!("migrations/0034_shared_items_in_records.sql"),
        Some(Step::Before(records::move_shared_items)),
    ),
    (
        35,
        include_str!("migrations/0035_alerts_in_records.sql"),
        Some(Step::Before(records::move_alerts)),
    ),
    (
        36,
        include_str!("migrations/0036_outbox_in_records.sql"),
        Some(Step::Before(records::move_outbox)),
    ),
    (
        37,
        include_str!("migrations/0037_numbering_in_records.sql"),
        Some(Step::Before(records::move_numbering)),
    ),
    (
        38,
        include_str!("migrations/0038_identities_in_records.sql"),
        Some(Step::Before(records::move_identities)),
    ),
    (
        39,
        include_str!("migrations/0039_dark_and_queue_in_records.sql"),
        Some(Step::Before(records::move_dark_and_queue)),
    ),
    (
        40,
        include_str!("migrations/0040_presence_and_fetches_in_records.sql"),
        Some(Step::Before(records::move_presence_and_fetches)),
    ),
    (
        41,
        include_str!("migrations/0041_space_claims_in_records.sql"),
        Some(Step::Before(records::move_space_claims)),
    ),
    (
        42,
        include_str!("migrations/0042_operations_in_records.sql"),
        Some(Step::Before(records::move_operations)),
    ),
    (
        43,
        include_str!("migrations/0043_directory_in_records.sql"),
        Some(Step::Before(records::move_directory)),
    ),
    (
        44,
        include_str!("migrations/0044_repositories_in_records.sql"),
        Some(Step::Before(records::move_repositories)),
    ),
    (
        45,
        include_str!("migrations/0045_pool_in_records.sql"),
        Some(Step::Before(records::move_pool)),
    ),
    (
        46,
        include_str!("migrations/0046_members_in_records.sql"),
        Some(Step::Before(records::move_members)),
    ),
    (
        47,
        include_str!("migrations/0047_pool_claim_displaces.sql"),
        Some(Step::Records(&[RecordEdit::Rewrite {
            kind: "hub_pool_claims",
            rewrite: kinds::unbid_claim,
        }])),
    ),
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
];

#[cfg(test)]
mod tests;
