//! The hub's operations kinds, which record where each operation across
//! machines stands, so that it resumes after a restart: a machine's on its
//! own spaces, the hub's on the spaces its directory lists, and the hub's
//! of each machine, such as the outcome of a move's ticket or a space
//! that leaves it.
//! [`docs/design/daemon.md`](../../../docs/design/daemon.md#operations-recorded-in-the-store)
//! says when a workflow keeps one.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{member_ids::MemberId, move_tickets::MoveTicket, space_ids::SpaceId};
use shoal_store::operation_kinds::StoredOperation;

use crate::packages::{HandingOver, Handover, KeptPackage, Sends};

shoal_states::states! {
    /// The kinds of operation a machine runs on its own spaces.
    MemberOperationKind {
        /// Keeping the hub's package of the space current.
        Package => "package",
        /// Handing the space over through the hub.
        Handover => "handover",
    }
}

shoal_store::operations_kind! {
    /// The operations a machine runs on its own spaces, which go with the
    /// space.
    pub(crate) MemberOperations(SpaceId, MemberOperationKind, MemberOperation)
        kind hub_member_operations;
    subjects = kind(shoal_store::space_records::SpaceKind);
    schema = crate::SCHEMA;
    writer = MemberOperationWriter;
    samples = tests::member_operations();
}

/// An operation a machine runs on one of its spaces.
pub(crate) type MemberOperationRecord =
    StoredOperation<SpaceId, MemberOperationKind, MemberOperation>;

/// An operation's record. Its kind is a field beside it, and its fields
/// tell the kinds apart: a hand-over's names when it began, which a package's
/// sends, whose fields may all be absent, never do.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub(crate) enum MemberOperation {
    Handover(HandingOver),
    Package(Sends),
}

shoal_states::states! {
    /// The kinds of operation the hub runs on the spaces its directory
    /// lists.
    DirectoryOperationKind {
        /// Keeping the space's latest package.
        Package => "package",
    }
}

shoal_store::operations_kind! {
    /// The operations the hub runs on the spaces its directory lists, which
    /// go with a space's listing.
    pub(crate) DirectoryOperations(SpaceId, DirectoryOperationKind, DirectoryOperation)
        kind hub_directory_operations;
    subjects = kind(crate::directory::stored::ListingKind);
    schema = crate::SCHEMA;
    writer = DirectoryOperationWriter;
    samples = tests::directory_operations();
}

/// An operation the hub runs on a listed space.
pub(crate) type DirectoryOperationRecord =
    StoredOperation<SpaceId, DirectoryOperationKind, DirectoryOperation>;

/// An operation's record. Its kind is a field beside it, and its fields
/// tell the kinds apart.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub(crate) enum DirectoryOperation {
    Package(KeptPackage),
}

shoal_states::states! {
    /// The kinds of operation the hub records of a machine.
    MachineOperationKind {
        /// The outcome of a move's ticket, whose subject is the machine the
        /// move goes to.
        MoveTicket => "move_ticket",
        /// A space that leaves the machine, handed over or taken over, until
        /// it continues elsewhere and the machine retired its copy.
        Handover => "handover",
    }
}

shoal_store::operations_kind! {
    /// The operations the hub records of each machine, which go with the
    /// machine's membership. A ticket's outcome outlives the listing of the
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

/// An operation the hub records of a machine.
pub(crate) type MachineOperationRecord =
    StoredOperation<MemberId, MachineOperationKind, MachineOperation>;

/// An operation's record. Its kind is a field beside it, and its fields
/// tell the kinds apart: a ticket names one, which a hand-over never does.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub(crate) enum MachineOperation {
    MoveTicket(Ticket),
    Handover(Handover),
}

/// A move's ticket, and the space the move takes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct Ticket {
    pub ticket: MoveTicket,
    pub space: SpaceId,
}

#[cfg(test)]
mod tests;
