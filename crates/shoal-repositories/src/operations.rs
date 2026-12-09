//! The operations on repositories, each of which records where a
//! multi-step operation on a repository stands, so that it resumes after a
//! restart.
use schemars::JsonSchema;
use serde::de::{Deserializer, Error as _};
use serde::{Deserialize, Serialize};
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::state::RepositoryOperationKind;
use shoal_store::operation_kinds::StoredOperation;
use shoal_store::repositories::RepositoryKind;

use crate::moves::intent::MoveRecord;
use crate::removal::RemovalRecord;

shoal_store::operations_kind! {
    /// The operations on repositories, each of which goes with its
    /// repository.
    pub RepositoryOperations(RepositoryId, RepositoryOperationKind, RepositoryOperation)
        kind repository_operations;
    subjects = kind(RepositoryKind);
    schema = crate::SCHEMA;
    writer = RepositoryOperationWriter;
    samples = tests::operations();
}

/// An operation on a repository, as its kind holds it.
pub type RepositoryOperationRecord =
    StoredOperation<RepositoryId, RepositoryOperationKind, RepositoryOperation>;

/// What an operation on a repository carries. Its operation keeps its
/// kind beside it, and its record tells the kinds apart by their fields.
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
