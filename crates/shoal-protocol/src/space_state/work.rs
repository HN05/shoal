//! The work region: whether a space's assignment is open or done, and
//! whether blockers hold it.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_refs::CommitId;

use super::SpaceSnapshot;

/// Whether the assignment is open or done at a HEAD, and whether blockers
/// hold it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Work {
    /// What `shoal done` recorded; none while the work is open.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub done: Option<Done>,
    /// Whether its progress records what blocks it.
    pub blocked: bool,
}

/// A finished assignment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Done {
    pub head: CommitId,
    /// Whether completion asked for the space's cleanup.
    pub cleanup: bool,
    /// Whether another branch has HEAD's work under other commits.
    pub integrated: bool,
}

impl Work {
    pub(super) fn of(snapshot: &SpaceSnapshot) -> Self {
        Self {
            done: (snapshot.completion.as_ref()).map(|completion| Done {
                head: completion.head.clone(),
                cleanup: completion.cleanup,
                integrated: completion.integrated,
            }),
            blocked: snapshot.blocked,
        }
    }
}

#[cfg(test)]
mod tests;
