use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_refs::{BranchName, CommitId};

use crate::numbers::PullNumber;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ForgeBranch {
    pub name: BranchName,
    pub head: CommitId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub committed_at: Option<String>,
    pub protected: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct OpenPull {
    pub number: PullNumber,
    pub head: BranchName,
    pub fork: bool,
    pub base: Option<BranchName>,
}

impl OpenPull {
    pub fn joins(&self, branch: &BranchName) -> bool {
        (!self.fork && &self.head == branch) || self.base.as_ref() == Some(branch)
    }
}
