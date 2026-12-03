//! The spaces' operations table, which records where each multi-step
//! operation on a space stands, so that it resumes after a restart.
//! [`docs/design/daemon.md`](../../../../docs/design/daemon.md#operations-recorded-in-the-store)
//! says when a workflow keeps one.
use schemars::JsonSchema;
use serde::de::{Deserializer, Error as _};
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::state::SpaceOperationKind;
use shoal_store::operations::OperationsTable;

use crate::conversions::Pending;
use crate::spaces::export::records::{StoredMove, WaitingMove};

/// The table, which core's schema holds, since core's reads of the spaces'
/// agents name it.
pub enum SpaceOperations {}

impl OperationsTable for SpaceOperations {
    const TABLE: &'static str = "space_operations";
    type Subject = SpaceId;
    type Kind = SpaceOperationKind;
    type Record = SpaceOperationRecord;
}

shoal_store::stored_record! {
    /// The record of an operation on a space, one variant by kind.
    pub SpaceOperationRecord(SpaceOperation) in space_operations.record;
    samples = samples();
}

/// Its operation keeps its kind in a column, and its record tells the
/// kinds apart by their fields.
#[derive(Debug, Clone, Serialize, JsonSchema)]
#[serde(untagged)]
pub enum SpaceOperation {
    Conversion(Pending),
    Move(Box<StoredMove>),
    Waiting(Box<WaitingMove>),
}

impl<'de> Deserialize<'de> for SpaceOperation {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        // Decoded as the fields it has tell its kind apart, so that a
        // failure names what the record lacks: only a move under way
        // carries a ticket, and only one that waits its order.
        let record = serde_json::Value::deserialize(deserializer)?;
        let decoded = if record.get("ticket").is_some() {
            serde_json::from_value(record).map(|moved| Self::Move(Box::new(moved)))
        } else if record.get("order").is_some() {
            serde_json::from_value(record).map(|waits| Self::Waiting(Box::new(waits)))
        } else {
            serde_json::from_value(record).map(Self::Conversion)
        };
        decoded.map_err(D::Error::custom)
    }
}

#[cfg(test)]
fn samples() -> Vec<SpaceOperation> {
    let conversions = crate::conversions::pending::tests::samples().into_iter();
    let moves = crate::spaces::export::records::tests::samples().into_iter();
    let waiting = crate::spaces::export::records::tests::waiting().into_iter();
    (conversions.map(SpaceOperation::Conversion))
        .chain(moves.map(|moved| SpaceOperation::Move(Box::new(moved))))
        .chain(waiting.map(|waits| SpaceOperation::Waiting(Box::new(waits))))
        .collect()
}
