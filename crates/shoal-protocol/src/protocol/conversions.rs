use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{Forwarding, Target};
use crate::{
    agent::{Agent, ModelChoice},
    config::{modes::ModeName, permissions::PermissionChange},
    space_names::SpaceSelector,
};

/// How a converted space's agent goes on. Another tool that `agent` names
/// takes the work over in a new session from copies of the space's sessions.
/// Without one, the agent goes on from a fork of its session. Either is told
/// `note` after its mode's instructions.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AgentChange {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<Agent>,
    #[serde(default, flatten)]
    pub model: ModelChoice,
    #[serde(default, skip_serializing_if = "PermissionChange::is_empty")]
    pub permissions: PermissionChange,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct AgentSwitch {
    pub space: crate::model::Space,
    pub from: Option<Agent>,
    pub to: Agent,
    /// The mode the agent restarts in.
    pub mode: ModeName,
    /// The conversion recorded for it, which the space's overview names until
    /// it ends.
    pub operation: i64,
    /// It waits for the running agent's turn to end.
    pub after_turn: bool,
}

impl AgentChange {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ConversionMethod {
    /// Record that the agent of `space` restarts in `mode`, or that its work
    /// goes over to the agent tool `agent` names, or both, once the turn of
    /// its running agent ends, or without waiting for a turn from a stopped
    /// or asleep one. The space's worktree stays as it is. Answers with
    /// [`super::Body::AgentSwitch`] once it is recorded.
    Convert {
        space: SpaceSelector,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mode: Option<ModeName>,
        agent: AgentChange,
    },
}

impl ConversionMethod {
    pub(super) fn reads_only(&self) -> bool {
        match self {
            Self::Convert { .. } => false,
        }
    }

    pub(super) fn repeatable(&self) -> bool {
        match self {
            Self::Convert { .. } => false,
        }
    }
}

impl ConversionMethod {
    pub fn forwarding(&self) -> Forwarding {
        match self {
            Self::Convert { .. } => Forwarding::Online,
        }
    }

    pub fn target(&self) -> Option<Target<'_>> {
        match self {
            Self::Convert { space, .. } => Some(Target::Space(space)),
        }
    }
}
