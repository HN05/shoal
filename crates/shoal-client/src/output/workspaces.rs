use std::path::PathBuf;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use shoal_protocol::model::WorkspaceRef;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Directory {
    pub path: PathBuf,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Bases {
    pub base_workspace: Option<WorkspaceRef>,
    pub stacked_workspaces: Vec<WorkspaceRef>,
}
