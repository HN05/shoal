use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::items::reference::{ItemInput, ItemRef};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct SubIssueChanges {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub add: Vec<ItemInput>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub remove: Vec<ItemInput>,
}

impl SubIssueChanges {
    pub fn is_empty(&self) -> bool {
        self.add.is_empty() && self.remove.is_empty()
    }
}

/// The sub-issues of `issue`, as its forge records them after a change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SubIssueList {
    pub issue: ItemRef,
    pub sub_issues: Vec<ItemRef>,
}
