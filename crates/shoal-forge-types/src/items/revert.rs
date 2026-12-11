use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_refs::CommitId;

use crate::items::item::Item;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MergedPull {
    pub item: Item,
    pub merge_commit: CommitId,
    pub head: CommitId,
    pub commits: Vec<CommitId>,
    pub head_ref: Option<String>,
}

/// What a PR's merge left on its base branch, which a revert with Git
/// undoes, as [`MergedPull`] reads it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MergeFacts {
    pub merge_commit: CommitId,
    pub head: CommitId,
    pub commits: Vec<CommitId>,
    pub head_ref: Option<String>,
}

impl MergedPull {
    pub fn facts(&self) -> MergeFacts {
        MergeFacts {
            merge_commit: self.merge_commit.clone(),
            head: self.head.clone(),
            commits: self.commits.clone(),
            head_ref: self.head_ref.clone(),
        }
    }
}
