//! The hub's operations tables, which record where each operation across
//! machines stands, so that it resumes after a restart: a machine's on its
//! own spaces, the hub's on the spaces its directory lists, and the hub's
//! of each machine, such as the outcome of a move's ticket or a space
//! that leaves it.
//! [`docs/design/daemon.md`](../../../docs/design/daemon.md#operations-recorded-in-the-store)
//! says when a workflow keeps one.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{member_ids::MemberId, move_tickets::MoveTicket, space_ids::SpaceId};
use shoal_store::operations::OperationsTable;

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

/// The operations a machine runs on its own spaces, which the hub's schema
/// holds.
pub(crate) enum MemberOperations {}

impl OperationsTable for MemberOperations {
    const TABLE: &'static str = "hub_member_operations";
    type Subject = SpaceId;
    type Kind = MemberOperationKind;
    type Record = MemberOperationRecord;
}

shoal_store::stored_record! {
    /// The record of an operation a machine runs on one of its spaces, one
    /// variant by kind.
    pub(crate) MemberOperationRecord(MemberOperation) in hub_member_operations.record;
    schema = crate::SCHEMA;
    samples = (crate::packages::sends_samples().into_iter().map(MemberOperation::Package))
        .chain(crate::packages::handing_samples().into_iter().map(MemberOperation::Handover))
        .collect();
}

/// An operation's record. Its kind is a column, and its fields tell the
/// kinds apart: a hand-over's names when it began, which a package's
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

/// The operations the hub runs on the spaces its directory lists, which go
/// with a space's listing.
pub(crate) enum DirectoryOperations {}

impl OperationsTable for DirectoryOperations {
    const TABLE: &'static str = "hub_directory_operations";
    type Subject = SpaceId;
    type Kind = DirectoryOperationKind;
    type Record = DirectoryOperationRecord;
}

shoal_store::stored_record! {
    /// The record of an operation the hub runs on a listed space, one
    /// variant by kind.
    pub(crate) DirectoryOperationRecord(DirectoryOperation) in hub_directory_operations.record;
    schema = crate::SCHEMA;
    samples = crate::packages::kept_samples().into_iter().map(DirectoryOperation::Package).collect();
}

/// An operation's record. Its kind is a column, and its fields tell the
/// kinds apart.
#[derive(Serialize, Deserialize, JsonSchema)]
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

/// The operations the hub records of each machine, which go with the
/// machine's membership. A ticket's outcome outlives the listing of the
/// space it moves, as a removed space's record has none, and a space's
/// hand-over outlives the space's listing, since the machine it left
/// retires its copy after the space ended elsewhere too.
pub(crate) enum MachineOperations {}

impl OperationsTable for MachineOperations {
    const TABLE: &'static str = "hub_machine_operations";
    type Subject = MemberId;
    type Kind = MachineOperationKind;
    type Record = MachineOperationRecord;
}

shoal_store::stored_record! {
    /// The record of an operation the hub records of a machine, one
    /// variant by kind.
    pub(crate) MachineOperationRecord(MachineOperation) in hub_machine_operations.record;
    schema = crate::SCHEMA;
    samples = (0..2)
        .map(|n| MachineOperation::MoveTicket(Ticket {
            ticket: format!("ticket-{n}").into(),
            space: format!("space-{n}").into(),
        }))
        .chain(crate::packages::handover_samples().into_iter().map(MachineOperation::Handover))
        .collect();
}

/// An operation's record. Its kind is a column, and its fields tell the
/// kinds apart: a ticket names one, which a hand-over never does.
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
