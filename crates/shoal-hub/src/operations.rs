//! These kinds record where each operation across machines stands, so that
//! it resumes after a restart.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{member_ids::MemberId, move_tickets::MoveTicket, space_ids::SpaceId};
use shoal_store::operation_kinds::StoredOperation;

use crate::packages::{HandingOver, Handover, KeptPackage, Sends};

shoal_states::states! {
    MemberOperationKind {
        Package => "package",
        Handover => "handover",
    }
}

shoal_store::operations_kind! {
    pub(crate) MemberOperations(SpaceId, MemberOperationKind, MemberOperation)
        kind hub_member_operations;
    subjects = kind(shoal_store::space_records::SpaceKind);
    schema = crate::SCHEMA;
    writer = MemberOperationWriter;
    samples = tests::member_operations();
}

pub(crate) type MemberOperationRecord =
    StoredOperation<SpaceId, MemberOperationKind, MemberOperation>;

/// The fields tell the kinds apart: a hand-over's names when it began, which
/// a package's sends, whose fields may all be absent, never do.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub(crate) enum MemberOperation {
    Handover(HandingOver),
    Package(Sends),
}

shoal_states::states! {
    DirectoryOperationKind {
        Package => "package",
    }
}

shoal_store::operations_kind! {
    pub(crate) DirectoryOperations(SpaceId, DirectoryOperationKind, DirectoryOperation)
        kind hub_directory_operations;
    subjects = kind(crate::directory::stored::ListingKind);
    schema = crate::SCHEMA;
    writer = DirectoryOperationWriter;
    samples = tests::directory_operations();
}

pub(crate) type DirectoryOperationRecord =
    StoredOperation<SpaceId, DirectoryOperationKind, DirectoryOperation>;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub(crate) enum DirectoryOperation {
    Package(KeptPackage),
}

shoal_states::states! {
    MachineOperationKind {
        MoveTicket => "move_ticket",
        Handover => "handover",
    }
}

shoal_store::operations_kind! {
    /// A ticket's outcome outlives the listing of the
    /// space it moves, as a removed space's record has none, and a space's
    /// hand-over outlives the space's listing, since the machine it left
    /// retires its copy after the space ended elsewhere too.
    pub(crate) MachineOperations(MemberId, MachineOperationKind, MachineOperation)
        kind hub_machine_operations;
    subjects = kind(crate::members::record::HubMemberKind);
    schema = crate::SCHEMA;
    writer = MachineOperationWriter;
    samples = tests::machine_operations();
}

pub(crate) type MachineOperationRecord =
    StoredOperation<MemberId, MachineOperationKind, MachineOperation>;

/// The fields tell the kinds apart: a ticket names one, which a hand-over
/// never does.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub(crate) enum MachineOperation {
    MoveTicket(Ticket),
    Handover(Handover),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct Ticket {
    pub ticket: MoveTicket,
    pub space: SpaceId,
}

#[cfg(test)]
mod tests;
