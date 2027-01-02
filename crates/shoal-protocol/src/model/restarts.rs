use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AgentRestart {
    /// Interrupt the turn under way instead of waiting for its end.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub now: bool,
    /// In a new session, without the conversation so far.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub fresh: bool,
    /// The agent's next task, in place of continuing an interrupted turn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub in_place: bool,
    /// One at a time with the other sequential restarts the daemon holds,
    /// each at least the admission stagger after the previous start.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sequential: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub change: Option<crate::config::permissions::PermissionChange>,
}

impl AgentRestart {
    pub fn brief(&self) -> Option<RestartBrief> {
        let brief = RestartBrief {
            fresh: self.fresh,
            prompt: self.prompt.clone(),
        };
        (brief != RestartBrief::default()).then_some(brief)
    }
}

/// How a restarted agent goes on, other than where its session left off.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RestartBrief {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub fresh: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RestartAnswer {
    #[serde(flatten)]
    pub outcome: RestartOutcome,
    /// The options of the restart this one replaced. Its permissions carry
    /// over.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub superseded: Option<AgentRestart>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum RestartOutcome {
    Restarted {
        agent: crate::agent::Agent,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        place: Option<crate::sessions::Origin>,
    },
    Waits {
        agent: crate::agent::Agent,
        waits: RestartWait,
    },
    Skipped {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        agent: Option<crate::agent::Agent>,
        reason: String,
    },
    /// No agent the request may restart runs in the space: none runs, only
    /// ones protection stopped, or another agent than the one it named.
    Absent {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        agent: Option<crate::agent::Agent>,
        reason: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RestartWait {
    Turn,
    Line,
    /// The stopped agent's remaining processes to exit, which `issue` keeps
    /// from being proven, until the user ends them.
    Processes {
        issue: String,
    },
}
