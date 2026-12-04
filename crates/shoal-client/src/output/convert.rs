//! What `shoal convert` prints.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use shoal_protocol::model::Workspace;

/// A converted space: the workspace a chat became, set up, or the
/// workspace that becomes a chat once its agent's turn ends.
#[derive(Serialize, Deserialize, JsonSchema)]
pub struct Converted {
    /// Whether the space has a worktree once converted. The workspace beside
    /// it keeps its own until then.
    pub worktree: bool,
    #[serde(flatten)]
    pub workspace: Workspace,
}
