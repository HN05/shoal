//! What workspace commands print.
use std::path::PathBuf;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::output::outputs;
use shoal_protocol::model::WorkspaceRef;

/// A workspace's directory.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Directory {
    pub path: PathBuf,
}

/// The workspace a workspace builds on, and those built on it.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Bases {
    pub base_workspace: Option<WorkspaceRef>,
    pub stacked_workspaces: Vec<WorkspaceRef>,
}

outputs!(Directory, Bases);
