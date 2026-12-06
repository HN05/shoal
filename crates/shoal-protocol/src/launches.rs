//! What a start asks for, which the daemon resolves into a space and an
//! agent.
use std::{collections::BTreeMap, path::PathBuf};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use shoal_ids::{
    agent_session_ids::AgentSessionId,
    checkpoint_numbers::CheckpointNumber,
    space_ids::{SpaceId, SpaceNumber},
};
use shoal_refs::CommitId;
use shoal_schedule::priority::Priority;

use crate::{
    agent::{Agent, ModelChoice},
    config::{modes::ModeName, permissions::PermissionsConfig},
    forge::items::reference::ItemInput,
    space_names::{SpaceName, SpaceSelector},
};

mod labelled;
pub mod placing;
pub mod settling;
mod target;

pub use labelled::{LabelledMode, SeveralModes};
pub use target::StartTarget;

/// What `shoal start` takes, as the command line gave it. The daemon decides
/// what it leaves out, such as the mode, the kind of space and the
/// repository.
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct Launch {
    /// The positional argument: a registered repository, or an issue, PR,
    /// CI run or branch it starts on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<StartTarget>,
    /// The repository `--repo` names, for an issue number or a link.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository: Option<String>,
    /// The branch a workspace starts on, as `git switch` takes it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    /// The exact directory of a new worktree.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<PathBuf>,
    /// The ref a new branch starts from, or an existing one compares with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<String>,
    /// The Git profile of a new worktree.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub git_profile: Option<String>,
    /// The issue the agent starts on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issue: Option<ItemChoice>,
    /// The PR whose branch a new workspace starts on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pr: Option<ItemChoice>,
    /// The CI run the agent starts on, by its URL or the number in it,
    /// which says where it starts: in its PR's or branch's workspace, or
    /// else in a chat.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ci: Option<ItemChoice>,
    /// The workspace whose files a new workspace copies.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copy: Option<SpaceChoice>,
    /// The checkpoint of the copied workspace whose files it copies instead.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checkpoint: Option<CheckpointNumber>,
    /// The copy that another joined machine carried here, which the new
    /// branch at `base` starts with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub carried_copy: Option<CarriedCopy>,
    /// Skip a new workspace's setup.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub skip_setup: bool,
    /// A new workspace whose every removal deletes it whatever it holds.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub disposable: bool,
    /// The existing workspace whose own agent starts instead of a new
    /// space's.
    #[serde(default, skip_serializing_if = "Option::is_none", rename = "in")]
    pub in_workspace: Option<SpaceChoice>,
    /// The spaces whose worktrees the space reads from its start.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reads: Vec<SpaceSelector>,
    /// Discard the stopped or asleep agent of the existing workspace the
    /// agent starts in, so the new agent takes its place.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub replace: bool,
    /// The mode the agent starts in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<ModeName>,
    /// The agent to start.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<Agent>,
    /// The model and effort requested over the configured ones.
    #[serde(default, skip_serializing_if = "ModelChoice::is_empty")]
    pub model: ModelChoice,
    /// The session the agent starts from a fork of.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fork: Option<AgentSessionId>,
    /// The space whose agent's session the agent starts from a fork of,
    /// which settles `fork`: [`SpaceChoice::Current`] for the one the start
    /// copies, starts in or goes below, else the one it is made in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fork_from: Option<SpaceChoice>,
    /// The new space's name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<SpaceName>,
    /// The new space's priority.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub priority: Option<Priority>,
    /// The permissions given to the agent, whatever its mode's.
    #[serde(default, skip_serializing_if = "PermissionsConfig::is_empty")]
    pub permissions: PermissionsConfig,
    /// The space the new one goes below.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<SpaceSelector>,
    /// The spaces, queued agents and issues the agent waits for.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blockers: Vec<String>,
    /// Whether the space takes on its issue while other spaces work it.
    #[serde(default, skip_serializing_if = "crate::links::issue::Claim::is_sole")]
    #[schemars(extend("default" = "sole"))]
    pub claim: crate::links::issue::Claim,
    /// Start the agent at once regardless of the heavy slots.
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
    /// What the agent is told to do, passed on to it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub task: Vec<String>,
    /// The agent's first message when no issue gives it one, such as the
    /// subject `shoal repo setup` gives its agent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt: Option<String>,
    /// The setup the launch starts, whose agent alone starts in the setup
    /// mode.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub setup: Option<Setup>,
    /// The directory the start is made in, whose checkout or worktree names
    /// the repository or workspace the start leaves out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub directory: Option<PathBuf>,
    /// The variables of the terminal whose host opens the agent's place;
    /// without them, the default host opens it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub env: Option<BTreeMap<String, String>>,
    /// The environment a new workspace's setup runs in: the caller's,
    /// without its secrets; the daemon's own without one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub setup_env: Option<BTreeMap<String, String>>,
    /// Why no terminal host the caller reaches could start its agent in the
    /// background, which refuses a launch that starts one before it creates
    /// anything.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unplaceable: Option<String>,
    /// The joined machine the space starts on, by its name or ID; the
    /// caller's machine without one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<String>,
    /// What a launch another joined machine forwarded here carries of what
    /// that machine read for it; none for one made on this machine.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forwarded: Option<Carried>,
    /// The space a machine that claimed the start from the hub's pool
    /// records it in, as the caller's machine named and numbered it; none
    /// for a start that went to its machine at once.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pooled: Option<PooledSpace>,
}

impl Launch {
    /// The start of a reviewer's agent, `agent` with `model`, in its
    /// workspace `space` in the `review` mode, on this machine, told `task`.
    pub fn of_reviewer(
        space: &SpaceId,
        agent: Agent,
        model: ModelChoice,
        task: Vec<String>,
    ) -> Self {
        Self {
            in_workspace: Some(SpaceChoice::Space(SpaceSelector::id(space))),
            mode: Some(ModeName::REVIEW),
            agent: Some(agent),
            model,
            task,
            needs_this_machine: true,
            ..Self::default()
        }
    }

    /// What made the start, as the joined machine that forwarded it here
    /// vouches; none for a start no machine carried here.
    pub fn carried_source(&self) -> Option<&LaunchSource> {
        self.forwarded.as_ref()?.source.as_ref()
    }
}

/// The space of a pooled start, which the machine that claims the start
/// records under this ID and number.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PooledSpace {
    pub id: SpaceId,
    pub number: SpaceNumber,
}

/// What a launch forwarded from another joined machine carries of what that
/// machine read for it, in a form this machine reads alike.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Carried {
    /// The URL of the origin of the repository it starts in, which this
    /// machine registers as a URL clone where it has none of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
    /// The origin's branch that holds the launch's base, which this machine
    /// fetches before it starts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_branch: Option<String>,
    /// The commit the launch's base names that the other machine carried
    /// here first, under a ref of Shoal's own, which this machine keeps
    /// only while something it records needs the commit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<CommitId>,
    /// The config file its repository tracks, as TOML, which this machine
    /// reads a launch's modes under where it has none of the repository.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tracked_config: Option<String>,
    /// What made the start, which the other machine vouches for; none with
    /// a request that starts nothing, such as one for its modes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<LaunchSource>,
}

/// A copy that another joined machine carried here for a launch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CarriedCopy {
    /// The commit on the launch's base keeping the copied files, which its
    /// new branch starts with unsaved.
    pub files: shoal_refs::CommitId,
    /// The branch the copy takes where the launch names none, named after
    /// the copied one's and suffixed where it is taken, as a local copy's.
    pub name: String,
}

/// What a setup launch sets up, which decides the space its agent starts in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Setup {
    /// The config of the repository the launch names, in a workspace on its
    /// setup branch, as `shoal repo setup` starts it.
    Repository,
    /// The global config, in a chat without a repository, as `shoal config
    /// setup` starts it.
    Config,
}

/// What made a launch, which the journal records with its agent's start.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LaunchSource {
    /// A start someone made, such as with `shoal start`.
    Manual,
    /// The firing of the trigger `name`.
    Trigger { name: String },
}

impl std::fmt::Display for LaunchSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Manual => f.write_str("manual"),
            Self::Trigger { name } => write!(f, "trigger {name}"),
        }
    }
}

/// The issue or PR a start names.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ItemChoice {
    /// One a terminal picks among the repository's open ones.
    Pick,
    /// The item of this number or URL.
    Named(ItemInput),
}

impl ItemChoice {
    /// The item it names, if it names one.
    pub fn named(&self) -> Option<&ItemInput> {
        match self {
            Self::Pick => None,
            Self::Named(issue) => Some(issue),
        }
    }
}

impl From<Option<ItemInput>> for ItemChoice {
    /// A flag such as `--issue` with a value, else without one.
    fn from(issue: Option<ItemInput>) -> Self {
        issue.map_or(Self::Pick, Self::Named)
    }
}

/// A space a start names, or the one it is made in.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SpaceChoice {
    /// The workspace the start is made in.
    Current,
    Space(SpaceSelector),
}

impl From<Option<SpaceSelector>> for SpaceChoice {
    /// A flag such as `--in` with a value, else without one.
    fn from(space: Option<SpaceSelector>) -> Self {
        space.map_or(Self::Current, Self::Space)
    }
}

impl SpaceChoice {
    /// The space it names, if it names one.
    pub fn named(&self) -> Option<&SpaceSelector> {
        match self {
            Self::Current => None,
            Self::Space(space) => Some(space),
        }
    }
}
