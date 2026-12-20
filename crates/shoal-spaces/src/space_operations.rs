use schemars::JsonSchema;
use serde::de::{Deserializer, Error as _};
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::state::SpaceOperationKind;
use shoal_store::operation_kinds::StoredOperation;

use crate::conversions::Pending;
use crate::merges::MergeRecord;
use crate::preparations::PreparationRecord;
use crate::spaces::export::records::{StoredMove, WaitingMove};
use crate::unmerges::UnmergeRecord;

shoal_store::operations_kind! {
    /// The operations on spaces: where each multi-step operation on a
    /// space stands, so that it resumes after a restart, which goes with
    /// its space.
    /// [`docs/design/daemon.md`](../../../../docs/design/daemon.md#operations-recorded-in-the-store)
    /// says when a workflow keeps one.
    pub SpaceOperations(SpaceId, SpaceOperationKind, SpaceOperation) kind space_operations;
    subjects = kind(shoal_store::space_records::SpaceKind);
    schema = crate::SCHEMA;
    writer = SpaceOperationWriter;
    samples = tests::operations();
}

/// An operation on a space, as its kind holds it.
pub type SpaceOperationRecord = StoredOperation<SpaceId, SpaceOperationKind, SpaceOperation>;

/// Its operation keeps its kind in a column, and its record tells the
/// kinds apart by their fields.
#[derive(Debug, Clone, Serialize, JsonSchema)]
#[serde(untagged)]
pub enum SpaceOperation {
    Conversion(Pending),
    Move(Box<StoredMove>),
    Waiting(Box<WaitingMove>),
    Preparation(Box<PreparationRecord>),
    Unmerge(Box<UnmergeRecord>),
    Merge(Box<MergeRecord>),
}

impl<'de> Deserialize<'de> for SpaceOperation {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        // Decoded as the fields it has tell its kind apart, so that a
        // failure names what the record lacks: only a move under way
        // carries a ticket, only one that waits its order, only a merge
        // its options, only an unmerge or a merge its plan, and only a
        // preparation its steps.
        let record = serde_json::Value::deserialize(deserializer)?;
        let decoded = if record.get("ticket").is_some() {
            serde_json::from_value(record).map(|moved| Self::Move(Box::new(moved)))
        } else if record.get("order").is_some() {
            serde_json::from_value(record).map(|waits| Self::Waiting(Box::new(waits)))
        } else if record.get("merge").is_some() {
            serde_json::from_value(record).map(|merging| Self::Merge(Box::new(merging)))
        } else if record.get("planned").is_some() {
            serde_json::from_value(record).map(|unmerging| Self::Unmerge(Box::new(unmerging)))
        } else if record.get("steps").is_some() {
            serde_json::from_value(record).map(|preparing| Self::Preparation(Box::new(preparing)))
        } else {
            serde_json::from_value(record).map(Self::Conversion)
        };
        decoded.map_err(D::Error::custom)
    }
}

#[cfg(test)]
mod tests;
