//! A worktree's identity.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::worktree_ids::{WorktreeId, WorktreeNumber};
use shoal_refs::BranchName;
use std::path::PathBuf;

/// A worktree another record refers to, with where it is and its branch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WorktreeRef {
    pub id: WorktreeId,
    #[serde(default)]
    pub number: WorktreeNumber,
    pub path: PathBuf,
    /// None for a worktree at a commit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<BranchName>,
}

impl WorktreeRef {
    /// How text for people names it, as in `worktree 3`.
    pub fn label(&self) -> String {
        format!("worktree {}", self.number)
    }
}
