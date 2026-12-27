use std::{collections::BTreeMap, path::PathBuf};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::priority::Priority;
use shoal_ids::{
    agent_session_ids::AgentSessionId,
    checkpoint_numbers::CheckpointNumber,
    firing_ids::FiringId,
    space_ids::{SpaceId, SpaceNumber},
};
use shoal_refs::CommitId;

use crate::{
    agent::{Agent, ModelChoice},
    config::{modes::ModeName, permissions::PermissionsConfig},
    forge::items::reference::ItemInput,
    model::WorktreeSelector,
    space_names::{SpaceName, SpaceSelector},
};

mod labelled;
pub mod placing;
pub mod settling;
mod target;

pub use labelled::{LabelledMode, SeveralModes};
pub use target::StartTarget;

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct Launch {
    #[serde(default, skip_serializing_if = "crate::labels::Labels::is_empty")]
    pub labels: crate::labels::Labels,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<StartTarget>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub git_profile: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issue: Option<ItemChoice>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pr: Option<ItemChoice>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ci: Option<ItemChoice>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copy: Option<SpaceChoice>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checkpoint: Option<CheckpointNumber>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub carried_copy: Option<CarriedCopy>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub skip_setup: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub disposable: bool,
    #[serde(default, skip_serializing_if = "Option::is_none", rename = "in")]
    pub in_workspace: Option<SpaceChoice>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reads: Vec<SpaceSelector>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub read_worktrees: Vec<WorktreeSelector>,
    /// The worktree the new space works in, in place of one of its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub write: Option<WorktreeSelector>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub replace: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<ModeName>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<Agent>,
    /// The agent tiers and switch the new space takes over its mode's.
    #[serde(
        default,
        skip_serializing_if = "crate::agent_tiers::SpaceAgentSettings::is_empty"
    )]
    pub agent_settings: crate::agent_tiers::SpaceAgentSettings,
    #[serde(default, skip_serializing_if = "ModelChoice::is_empty")]
    pub model: ModelChoice,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fork: Option<AgentSessionId>,
    /// The space whose agent's session the agent starts from a fork of,
    /// which settles `fork`: [`SpaceChoice::Current`] for the one the start
    /// copies, starts in or goes below, else the one it is made in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fork_from: Option<SpaceChoice>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<SpaceName>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub priority: Option<Priority>,
    #[serde(default, skip_serializing_if = "PermissionsConfig::is_empty")]
    pub permissions: PermissionsConfig,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<SpaceSelector>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blockers: Vec<String>,
    #[serde(default, skip_serializing_if = "crate::links::issue::Claim::is_sole")]
    #[schemars(extend("default" = "sole"))]
    pub claim: crate::links::issue::Claim,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub now: bool,
    /// The caller runs the agent of the workspace it starts in its own
    /// terminal or process, holding the agent's queue entry until the
    /// workspace is prepared and the queue lets it start. A launch the hub
    /// places on another machine starts there detached and at once instead,
    /// and the caller attaches to its agent.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub here: bool,
    /// The caller runs the agent only on this machine: one `--here` asks
    /// for, one that runs its own way, outside Shoal's terminal hosts, or
    /// one it waits for without a terminal, which attaches to no agent on
    /// another machine. Placement leaves the launch here.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub needs_this_machine: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub task: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub directory: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub env: Option<BTreeMap<String, String>>,
    /// The environment a new workspace's setup runs in: the caller's,
    /// without its secrets; the daemon's own without one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub setup_env: Option<BTreeMap<String, String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unplaceable: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forwarded: Option<Carried>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pooled: Option<PooledSpace>,
    /// The labels of the issue or PR it names, as the machine that pooled
    /// it read them to place it, which the machine that claims it chooses
    /// its mode by in place of the forge's current ones.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item_labels: Option<Vec<String>>,
}

impl Launch {
    pub fn of_reviewer(
        space: &SpaceId,
        agent: Option<Agent>,
        model: ModelChoice,
        task: Vec<String>,
    ) -> Self {
        Self {
            in_workspace: Some(SpaceChoice::Space(SpaceSelector::id(space))),
            mode: Some(ModeName::REVIEW),
            agent,
            model,
            task,
            needs_this_machine: true,
            ..Self::default()
        }
    }

    /// Whether the launch starts a new reviewer: a start in the `review`
    /// mode that names no workspace to start in, made on this machine.
    pub fn starts_reviewer(&self) -> bool {
        self.mode.as_ref() == Some(&ModeName::REVIEW)
            && self.in_workspace.is_none()
            && self.forwarded.is_none()
            && self.pooled.is_none()
    }

    pub fn carried_source(&self) -> Option<&LaunchSource> {
        self.forwarded.as_ref()?.source.as_ref()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PooledSpace {
    pub edits: Box<crate::hub::pool::BlockerEdits>,
    pub id: SpaceId,
    pub number: SpaceNumber,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Carried {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_branch: Option<String>,
    /// The commit the launch's base names that the other machine carried
    /// here first, under a ref of Shoal's own, which this machine keeps
    /// only while something it records needs the commit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<CommitId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tracked_config: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<LaunchSource>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CarriedCopy {
    pub files: shoal_refs::CommitId,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LaunchSource {
    Manual,
    Trigger { name: String, firing: FiringId },
}

impl LaunchSource {
    /// The firing a trigger's launch came from.
    pub fn firing(&self) -> Option<&FiringId> {
        match self {
            Self::Manual => None,
            Self::Trigger { firing, .. } => Some(firing),
        }
    }
}

impl std::fmt::Display for LaunchSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Manual => f.write_str("manual"),
            Self::Trigger { name, .. } => write!(f, "trigger {name}"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ItemChoice {
    Pick,
    Named(ItemInput),
}

impl ItemChoice {
    pub fn named(&self) -> Option<&ItemInput> {
        match self {
            Self::Pick => None,
            Self::Named(issue) => Some(issue),
        }
    }
}

impl From<Option<ItemInput>> for ItemChoice {
    fn from(issue: Option<ItemInput>) -> Self {
        issue.map_or(Self::Pick, Self::Named)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SpaceChoice {
    Current,
    Space(SpaceSelector),
}

impl From<Option<SpaceSelector>> for SpaceChoice {
    fn from(space: Option<SpaceSelector>) -> Self {
        space.map_or(Self::Current, Self::Space)
    }
}

impl SpaceChoice {
    pub fn named(&self) -> Option<&SpaceSelector> {
        match self {
            Self::Current => None,
            Self::Space(space) => Some(space),
        }
    }
}
