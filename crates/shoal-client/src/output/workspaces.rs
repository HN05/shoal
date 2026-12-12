use std::path::PathBuf;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use shoal_protocol::model::WrittenWorktree;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Directory {
    pub path: PathBuf,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Bases {
    pub base_worktree: Option<WrittenWorktree>,
    pub stacked_worktrees: Vec<WrittenWorktree>,
}
