use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::forge::items::item::Item;

/// What a merge, an automatic merge or its cancellation did to a PR.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct PullMerge {
    #[serde(flatten)]
    pub item: Item,
    /// Set where the repository's merge queue took the change instead of
    /// the forge.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub queue: Option<QueueChange>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum QueueChange {
    /// The user's login added the queue's label.
    Queued,
    /// The queue's label was removed.
    Unqueued,
}
