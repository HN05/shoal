//! What a place that a terminal restored learns when it offers to carry
//! out the restore of the agent that ran there.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::queue_entry_ids::QueueEntryId;
use shoal_ids::space_ids::SpaceId;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", tag = "outcome")]
pub enum RestoreHere {
    /// Admission started the restore `entry` of the agent of `space`, which
    /// the caller carries out in its place.
    Admitted { space: SpaceId, entry: QueueEntryId },
    /// The agent's earlier run has not ended yet in Shoal's records, so the
    /// caller asks again.
    Pending,
    /// Shoal restores no agent in this place.
    Declined {
        reason: Declined,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        space: Option<SpaceId>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Declined {
    /// The agent waits for `shoal resume`, as when its user stopped it.
    Stopped,
    /// The agent ran in another place, or another place restores it.
    Elsewhere,
    /// Nothing of the run remains to restore.
    Gone,
}
