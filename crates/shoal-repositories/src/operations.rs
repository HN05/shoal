//! The repositories' operations table, which records where each multi-step
//! operation on a repository stands, so that it resumes after a restart.
//! [`docs/design/daemon.md`](../../../../docs/design/daemon.md#operations-recorded-in-the-store)
//! says when a workflow keeps one.
use schemars::JsonSchema;
use serde::de::{Deserializer, Error as _};
use serde::{Deserialize, Serialize};
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::state::RepositoryOperationKind;
use shoal_store::operations::OperationsTable;

use crate::moves::intent::MoveRecord;
use crate::removal::RemovalRecord;

/// The table, which core's schema holds, since core's guards read whether
/// a repository moves or is being removed.
pub enum RepositoryOperations {}

impl OperationsTable for RepositoryOperations {
    const TABLE: &'static str = "repository_operations";
    type Subject = RepositoryId;
    type Kind = RepositoryOperationKind;
    type Record = RepositoryOperationRecord;
}

shoal_store::stored_record! {
    /// The record of an operation on a repository, one variant by kind.
    pub RepositoryOperationRecord(RepositoryOperation) in repository_operations.record;
    samples = tests::samples();
}

/// What an operation on a repository carries. Its operation keeps its
/// kind in a column, and its record tells the kinds apart by their fields.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(untagged)]
pub enum RepositoryOperation {
    Move(MoveRecord),
    Removal(RemovalRecord),
}

impl RepositoryOperation {
    /// The kind of its operation.
    pub fn kind(&self) -> RepositoryOperationKind {
        match self {
            Self::Move(_) => RepositoryOperationKind::Move,
            Self::Removal(_) => RepositoryOperationKind::Removal,
        }
    }
}

impl<'de> Deserialize<'de> for RepositoryOperation {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        // Decoded as the fields it has tell its kind apart, so that a
        // failure names what the record lacks rather than that no kind
        // matched: only a move's names its source.
        let record = serde_json::Value::deserialize(deserializer)?;
        let decoded = match record.get("source") {
            Some(_) => serde_json::from_value(record).map(Self::Move),
            None => serde_json::from_value(record).map(Self::Removal),
        };
        decoded.map_err(D::Error::custom)
    }
}

#[cfg(test)]
pub(crate) mod tests;
