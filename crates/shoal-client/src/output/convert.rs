//! What `shoal convert` prints.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::output::outputs;
use shoal_protocol::model::Workspace;

/// A converted space: the workspace a chat became, set up, or the
/// workspace that becomes a chat once its agent's turn ends.
#[derive(Serialize, Deserialize, JsonSchema)]
pub struct Converted {
    /// What the space is, or becomes: a workspace or a chat. The workspace
    /// beside it keeps its own `kind`, which names what it is until then.
    pub becomes: shoal_protocol::model::SpaceKind,
    #[serde(flatten)]
    pub workspace: Workspace,
}

outputs!(Converted, shoal_protocol::protocol::AgentSwitch);
