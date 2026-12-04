//! The dialogue in which the daemon settles a start: what it leaves open
//! for its caller to pick, and how the caller's answer goes back into the
//! launch. `docs/design/spaces.md` (Settling a start) describes it.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{
    member_ids::MemberId,
    repository_ids::RepositoryId,
    space_ids::{SpaceId, SpaceNumber},
};

use super::{
    ItemChoice, Launch, SpaceChoice, StartTarget,
    placing::{Placing, Terminal},
};
use crate::hub::placement::Decision;
use crate::space_names::SpaceSelector;
use crate::{
    agent::Agent,
    config::modes::ModeName,
    forge::{
        ci::run_action::Run,
        items::{
            item::Item,
            link::ItemKind,
            reference::{ItemInput, ItemRef},
        },
    },
    model::Repository,
};

/// What a start that settles its launch goes on to start.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Starts {
    /// An agent, as `shoal start` starts one.
    #[default]
    Agent,
    /// A workspace without an agent, as `shoal create` makes one.
    Workspace,
}

/// What the caller of a settling round holds of its dialogue besides the
/// launch.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Dialogue {
    #[serde(default)]
    pub answers: Answers,
    pub starts: Starts,
    /// The branch the caller picked as a new workspace's source, which the
    /// launch names nothing for yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<PickedSource>,
    /// What the caller's terminal reports, which the settled start's
    /// agent is placed by.
    #[serde(default)]
    pub terminal: Terminal,
    /// The hub's placement of the start as it settled, whose machine
    /// settles its later rounds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub placed: Option<Box<Decision>>,
    /// The machines placed starts that dropped out before their launch,
    /// which placement chooses no more.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skipped: Vec<MemberId>,
}

/// A branch a caller picked as a new workspace's source.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PickedSource {
    /// A new branch, which a start names later and a creation names next.
    NewBranch,
    /// An existing branch, which the caller picks next.
    ExistingBranch,
}

/// What the caller answers of what the daemon leaves open. Where it
/// answers nothing, the daemon takes the default, or refuses where there is
/// none, naming the flag that gives it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Answers {
    /// Nothing, as a caller without a terminal.
    #[default]
    Nothing,
    /// A yes or no and typed text, as a terminal without a picker.
    Prompts,
    /// Every choice, as a terminal with a picker.
    Picks,
}

impl Answers {
    pub fn prompts(self) -> bool {
        self != Self::Nothing
    }

    pub fn picks(self) -> bool {
        self == Self::Picks
    }
}

/// The daemon's answer to one round of the dialogue.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "settling", rename_all = "snake_case")]
pub enum Settling {
    /// What the caller picks next.
    Open(OpenChoice),
    /// The launch leaves nothing open.
    Settled(Box<Settled>),
    /// The hub's placement chose `decision`'s machine, which the caller
    /// names as its dialogue's `placed` from the next round on.
    Placed { decision: Box<Decision> },
    /// The machine the dialogue's `placed` names dropped out, so the caller
    /// skips it, takes back the answers it offered, and places the start
    /// again.
    DroppedOut { machine: MemberId },
}

/// A settled start, with how its caller runs or attaches to its agent. The
/// launch keeps leaving unnamed the mode and agent its caller did not pick,
/// which the machine the start goes to resolves.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Settled {
    /// The mode its agent starts in.
    pub mode: ModeName,
    /// The agent it starts, where this machine starts it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<Agent>,
    #[serde(default)]
    pub placing: Placing,
    /// The other machine the start goes to, which settled it; none for the
    /// caller's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<SettledMachine>,
}

/// The other machine a settled start goes to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SettledMachine {
    pub id: MemberId,
    pub name: String,
    /// The hub's placement that chose it, rather than a fact of the start,
    /// so another may take the start where it drops out before the launch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub placement: Option<Box<Decision>>,
}

impl SettledMachine {
    /// Name the machine in the `launch` its caller sends.
    pub fn apply(&self, launch: &mut Launch) {
        launch.machine = Some(self.id.to_string());
    }
}

/// What the daemon leaves open for the caller to pick, with the options it
/// offers, the default first where there is one.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "choice", rename_all = "snake_case")]
pub enum OpenChoice {
    /// The space a bare `--in`, `--copy` or `--fork` names, which the
    /// directory the start was made in does not, among those the request
    /// for `purpose` reaches.
    Space { purpose: SpacePurpose },
    /// Whether to register `source`, a checkout or URL the launch names
    /// that no registered repository is. Declining refuses the start with
    /// `refusal`.
    Registration { source: String, refusal: String },
    /// The repository the start goes in: among this machine's, then among
    /// those only `elsewhere`, other machines of the hub, register.
    Repository {
        options: Vec<Repository>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        elsewhere: Vec<OriginOption>,
    },
    /// The issue or PR the launch asks for without naming it, among the
    /// open ones, which carry `label` where its mode has one.
    Item {
        kind: ItemKind,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        label: Option<String>,
        options: Vec<Item>,
    },
    /// The CI run the launch asks for without naming it, among those still
    /// failing.
    Run { options: Vec<Run> },
    /// The mode the agent starts in.
    Mode { options: Vec<ModeOption> },
    /// What a new workspace starts from: a new branch, an existing one, an
    /// issue or a PR.
    Source,
    /// The existing branch a new workspace starts on.
    Branch { options: Vec<BranchOption> },
    /// The name of a new workspace's branch; `refused` says why the last
    /// one was refused.
    BranchName {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        refused: Option<String>,
    },
    /// The agent to start, among those installed.
    Agent { options: Vec<Agent> },
    /// The stopped or asleep agent of the existing workspace the start goes
    /// into, which the caller resumes or the start replaces.
    StoppedAgent { id: SpaceId, number: SpaceNumber },
}

/// What the space a start leaves open is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SpacePurpose {
    /// The existing workspace the agent starts in.
    In,
    /// The workspace a new workspace copies.
    Copy,
    /// The space whose agent's session the agent starts from a fork of.
    Fork,
}

/// A mode a start may take, with the space it starts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ModeOption {
    pub name: ModeName,
    /// Whether it opens a worktree for the space.
    pub worktree: bool,
    /// Whether the space has a repository; only a master session has none.
    pub repository: bool,
}

/// A repository that only other machines of the hub register, by its
/// origin, which the machine the start goes to registers where it has none.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct OriginOption {
    /// The URL its origin is fetched from, which the answer names it by.
    pub url: String,
    pub name: String,
    /// The names of the machines that register it.
    pub machines: Vec<String>,
}

/// A branch a new workspace may start on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct BranchOption {
    /// The branch as the launch names it: a local branch by its name, a
    /// remote's by its whole ref.
    pub branch: String,
    pub name: String,
    /// The remote it is a branch of; none for a local branch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote: Option<String>,
    /// The name of the workspace on it, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace: Option<String>,
}

/// The caller's answer to an [`OpenChoice`].
#[derive(Debug, Clone, PartialEq)]
pub enum Answer {
    /// The space picked for a purpose.
    Space(SpacePurpose, SpaceSelector),
    /// The repository registered or picked.
    Repository(RepositoryId),
    /// The URL of the origin of a repository only other machines register.
    Origin(String),
    /// The number of the issue or PR picked.
    Item(ItemKind, u64),
    Run(ItemRef),
    Mode(ModeName),
    /// A new or existing branch as the source.
    Source(PickedSource),
    /// An existing branch as the source, as the launch names it.
    Branch(String),
    /// An issue or PR as the source, which is picked next.
    SourceItem(ItemKind),
    /// The name of a new workspace's branch.
    BranchName(String),
    Agent(Agent),
    /// Replace the stopped or asleep agent.
    Replace,
}

impl Answer {
    /// Put the answer into the `launch` and `dialogue` of the next round.
    pub fn apply(self, launch: &mut Launch, dialogue: &mut Dialogue) {
        match self {
            Self::Space(SpacePurpose::In, space) => {
                launch.in_workspace = Some(SpaceChoice::Space(space))
            }
            Self::Space(SpacePurpose::Copy, space) => launch.copy = Some(SpaceChoice::Space(space)),
            Self::Space(SpacePurpose::Fork, space) => {
                launch.fork_from = Some(SpaceChoice::Space(space))
            }
            Self::Repository(id) => repository(launch, id.to_string()),
            Self::Origin(url) => repository(launch, url),
            Self::Item(ItemKind::Pr, number) => launch.pr = Some(named(number)),
            Self::Item(_, number) => launch.issue = Some(named(number)),
            Self::Run(run) => launch.ci = Some(ItemChoice::Named(ItemInput::Url(run))),
            Self::Mode(mode) => launch.mode = Some(mode),
            Self::Source(source) => dialogue.source = Some(source),
            Self::Branch(branch) | Self::BranchName(branch) => launch.branch = Some(branch),
            Self::SourceItem(ItemKind::Pr) => launch.pr = Some(ItemChoice::Pick),
            Self::SourceItem(_) => launch.issue = Some(ItemChoice::Pick),
            Self::Agent(agent) => launch.agent = Some(agent),
            Self::Replace => launch.replace = true,
        }
    }
}

/// A repository named positionally keeps its place, which refusals name.
fn repository(launch: &mut Launch, named: String) {
    match &mut launch.target {
        Some(StartTarget::Repository(positional)) => *positional = named,
        _ => launch.repository = Some(named),
    }
}

fn named(number: u64) -> ItemChoice {
    ItemChoice::Named(ItemInput::Number(number))
}

#[cfg(test)]
mod tests;
