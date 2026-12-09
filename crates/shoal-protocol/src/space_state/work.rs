use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_refs::CommitId;

use super::SpaceSnapshot;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Work {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub done: Option<Done>,
    pub blocked: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Done {
    pub head: CommitId,
    pub cleanup: bool,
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
