//! The hub's operations tables, which record where each operation across
//! machines stands, so that it resumes after a restart: a machine's on its
//! own spaces, and the hub's on the spaces its directory lists.
//! [`docs/design/daemon.md`](../../../docs/design/daemon.md#operations-recorded-in-the-store)
//! says when a workflow keeps one.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_store::operations::OperationsTable;

use crate::packages::{KeptPackage, Sends};

shoal_states::states! {
    /// The kinds of operation a machine runs on its own spaces.
    MemberOperationKind {
        /// Keeping the hub's package of the space current.
        Package => "package",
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
    samples = crate::packages::sends_samples().into_iter().map(MemberOperation::Package).collect();
}

/// An operation's record. Its kind is a column, and its fields tell the
/// kinds apart.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub(crate) enum MemberOperation {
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
