use std::path::PathBuf;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use shoal_protocol::model::{Workspace, WrittenWorktree};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Directory {
    pub path: PathBuf,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Bases {
    /// The ref the workspace's diff and reviews compare with.
    pub base_ref: Option<String>,
    pub base_worktree: Option<WrittenWorktree>,
    pub stacked_worktrees: Vec<WrittenWorktree>,
}

impl Bases {
    pub fn of(workspace: &Workspace) -> Self {
        Self {
            base_ref: workspace.checkout.base_ref().map(str::to_owned),
            base_worktree: workspace.base_worktree.clone(),
            stacked_worktrees: workspace.stacked_worktrees.clone(),
        }
    }
}
