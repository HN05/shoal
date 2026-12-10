use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use shoal_protocol::model::Workspace;

#[derive(Serialize, Deserialize, JsonSchema)]
pub struct Converted {
    /// Whether the space has a worktree once converted.
    pub worktree: bool,
    #[serde(flatten)]
    pub workspace: Workspace,
}
