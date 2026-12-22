use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::member_ids::MemberId;

use crate::change_log::Sequence;

/// Names whoever numbered a stream of changes: one run of a daemon's view,
/// or a hub's store. A store's change log is never one, since the view
/// publishes changes under sequence numbers an earlier batch used.
#[derive(
    Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(transparent)]
pub struct LogId(String);

impl LogId {
    pub fn generate() -> Self {
        Self(uuid::Uuid::new_v4().to_string())
    }
}

/// How far a replica holds a source machine's changes: through `sequence`
/// in the numbering of `log`. A sequence number of another log says nothing
/// of what the replica holds.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub struct Cursor {
    /// None for a machine in no hub.
    pub machine: Option<MemberId>,
    pub log: LogId,
    pub sequence: Sequence,
}
