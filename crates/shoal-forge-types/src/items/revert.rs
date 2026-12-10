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
