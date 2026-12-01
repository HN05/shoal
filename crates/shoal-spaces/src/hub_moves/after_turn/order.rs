//! What a move recorded to start after its agent's turn keeps as its row's
//! order.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{checkpoint_numbers::CheckpointNumber, space_ids::SpaceId};

use crate::transfer::{Consent, MoveDestination, MoveOrder};

shoal_store::stored_record! {
    /// A move that waits for its agent's turn to end, as its row keeps it.
    pub(super) OrderRecord(StoredOrder) in pending_moves.move_order;
    schema = crate::SCHEMA;
    samples = tests::samples();
}

/// The move's order.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub(super) struct StoredOrder {
    spaces: Vec<SpaceId>,
    destination: MoveDestination,
    recursive: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    keep: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    checkpoint: Option<CheckpointNumber>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    consent: Option<Consent>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    check_only: bool,
}

impl From<MoveOrder> for StoredOrder {
    fn from(order: MoveOrder) -> Self {
        let MoveOrder {
            spaces,
            destination,
            recursive,
            keep,
            checkpoint,
            consent,
            check_only,
        } = order;
        Self {
            spaces,
            destination,
            recursive,
            keep,
            checkpoint,
            consent,
            check_only,
        }
    }
}

impl From<StoredOrder> for MoveOrder {
    fn from(order: StoredOrder) -> Self {
        let StoredOrder {
            spaces,
            destination,
            recursive,
            keep,
            checkpoint,
            consent,
            check_only,
        } = order;
        Self {
            spaces,
            destination,
            recursive,
            keep,
            checkpoint,
            consent,
            check_only,
        }
    }
}

#[cfg(test)]
mod tests;
