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

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Starts {
    #[default]
    Agent,
    Workspace,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Dialogue {
    #[serde(default)]
    pub answers: Answers,
    pub starts: Starts,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<PickedSource>,
    #[serde(default)]
    pub terminal: Terminal,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub placed: Option<Box<Decision>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skipped: Vec<MemberId>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PickedSource {
    NewBranch,
    ExistingBranch,
}

/// What the caller answers of what the daemon leaves open. Where it
/// answers nothing, the daemon takes the default, or refuses where there is
/// none, naming the flag that gives it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Answers {
    #[default]
    Nothing,
    Prompts,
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

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "settling", rename_all = "snake_case")]
pub enum Settling {
    Open(OpenChoice),
    Settled(Box<Settled>),
    /// The hub's placement chose `decision`'s machine, which the caller
    /// names as its dialogue's `placed` from the next round on.
    Placed {
        decision: Box<Decision>,
    },
    /// The machine the dialogue's `placed` names dropped out, so the caller
    /// skips it, takes back the answers it offered, and places the start
    /// again.
    DroppedOut {
        machine: MemberId,
    },
}

/// The launch keeps leaving unnamed the mode and agent its caller did not
/// pick, which the machine the start goes to resolves.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Settled {
    pub mode: ModeName,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<Agent>,
    #[serde(default)]
    pub placing: Placing,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<SettledMachine>,
}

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
    pub fn apply(&self, launch: &mut Launch) {
        launch.machine = Some(self.id.to_string());
    }
}

/// What the daemon leaves open for the caller to pick, with the options it
/// offers, the default first where there is one.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "choice", rename_all = "snake_case")]
pub enum OpenChoice {
    Space {
        purpose: SpacePurpose,
    },
    Registration {
        source: String,
        refusal: String,
    },
    Repository {
        options: Vec<Repository>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        elsewhere: Vec<OriginOption>,
    },
    Item {
        kind: ItemKind,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        label: Option<String>,
        options: Vec<Item>,
    },
    Run {
        options: Vec<Run>,
    },
    Mode {
        options: Vec<ModeOption>,
    },
    Source,
    Branch {
        options: Vec<BranchOption>,
    },
    BranchName {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        refused: Option<String>,
    },
    Agent {
        options: Vec<Agent>,
    },
    StoppedAgent {
        id: SpaceId,
        number: SpaceNumber,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SpacePurpose {
    In,
    Copy,
    Fork,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ModeOption {
    pub name: ModeName,
    pub worktree: bool,
    /// Whether its workspace opens on a branch, which the start may name.
    pub branch: bool,
    pub repository: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct OriginOption {
    pub url: String,
    pub name: String,
    pub machines: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct BranchOption {
    /// The branch as the launch names it: a local branch by its name, a
    /// remote's by its whole ref.
    pub branch: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Answer {
    Space(SpacePurpose, SpaceSelector),
    Repository(RepositoryId),
    Origin(String),
    Item(ItemKind, u64),
    Run(ItemRef),
    Mode(ModeName),
    Source(PickedSource),
    Branch(String),
    SourceItem(ItemKind),
    BranchName(String),
    Agent(Agent),
    Replace,
}

impl Answer {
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
