use shoal_selectors::Selector;
use std::path::PathBuf;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::execution_ids::ExecutionId;

use super::{Forwarding, Lifetime, Target, operations::StartedWorkspace};
use crate::launches::{LaunchSource, SpaceChoice, settling::Dialogue};
use crate::space_names::SpaceSelector;
use crate::{
    agents::Delivery,
    launches::Launch,
    model::{QueueEntry, Space},
};

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LaunchMethod {
    /// Start an agent as `launch` asks. The daemon decides its mode, space
    /// and repository, and the journal records it as manual. Answers with
    /// [`super::Body::Launched`].
    Launch { launch: Box<Launch> },
    /// One round of the dialogue that settles `launch` before a start sends
    /// it: what the launch refuses, else what it leaves open for the
    /// caller to pick, else what the settled start reads. Answers with
    /// [`super::Body::Settling`].
    Settle {
        launch: Box<Launch>,
        #[serde(default)]
        dialogue: Dialogue,
    },
    /// The modes `launch` may start in, each with the space it starts, as
    /// this machine defines them, for another machine that settles a start
    /// that goes here. Answers with [`super::Body::LaunchModes`].
    LaunchModes { launch: Box<Launch> },
    /// Put `files`, those of the session that another machine's start here
    /// forks, where this machine's agents look for them. The repository
    /// whose origin is `origin` gives the settings, registered as a URL
    /// clone where there is none. Once the daemon answers with
    /// [`super::Body::Ok`], the caller writes each file's contents in turn
    /// and ends its side. The daemon answers again once they are in place.
    ReceiveSession {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        origin: Option<String>,
        files: Vec<crate::transcripts::SessionFile>,
    },
    /// How the caller whose terminal reports `terminal` enters `workspace`,
    /// which `launch` created without an agent, or reopened when `reused`.
    /// Answers with [`super::Body::Placing`].
    Entering {
        workspace: SpaceSelector,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        reused: bool,
        launch: Box<Launch>,
        #[serde(default)]
        terminal: crate::launches::placing::Terminal,
    },
}

impl LaunchMethod {
    pub fn lifetime(&self) -> Lifetime {
        match self {
            // A launch whose agent an app runs waits for the worker that
            // starts it.
            Self::Launch { .. } => Lifetime::Open,
            // It takes the files the caller writes.
            Self::ReceiveSession { .. } => Lifetime::Open,
            Self::Settle { .. } | Self::LaunchModes { .. } | Self::Entering { .. } => {
                Lifetime::Reply
            }
        }
    }
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct Launched {
    pub space: Box<Space>,
    /// Its agent's entry in the agent queue while the agent waits there;
    /// none once it runs, or when the launch starts no agent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry: Option<Box<QueueEntry>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
    pub start: Started,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub placement: Option<crate::hub::placement::Decision>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct PooledLaunch {
    pub space: crate::model::PooledEntry,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub placement: Option<crate::hub::placement::Unplaced>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

#[derive(Debug)]
pub enum LaunchAnswer {
    Launched(Box<Launched>),
    Pooled(Box<PooledLaunch>),
}

impl LaunchAnswer {
    pub fn launched(self) -> anyhow::Result<Launched> {
        match self {
            Self::Launched(launched) => Ok(*launched),
            Self::Pooled(pooled) => anyhow::bail!(
                "space {} waits in the hub's pool for a machine to claim it",
                Selector::from(pooled.space.number)
            ),
        }
    }
}

impl TryFrom<super::Body> for LaunchAnswer {
    type Error = anyhow::Error;

    #[expect(
        clippy::wildcard_enum_match_arm,
        reason = "every body but a launch's is unexpected here"
    )]
    fn try_from(body: super::Body) -> anyhow::Result<Self> {
        match body {
            super::Body::Launched(launched) => Ok(Self::Launched(Box::new(launched))),
            super::Body::LaunchPooled(pooled) => Ok(Self::Pooled(pooled)),
            body => Err(body.unexpected("Launched")),
        }
    }
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Started {
    /// In a new or, when `reused`, reopened workspace, which the operation
    /// it names prepares, or will once what it waits for allows, with the
    /// agent waiting in the queue for the preparation.
    Preparing {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        operation: Option<String>,
        #[serde(default)]
        reused: bool,
    },
    Worker,
    /// In a new chat whose agent waits in the queue behind `waiting`
    /// entries, this one included, or which the queue starts in a
    /// background place, as its entry says.
    Queued {
        waiting: usize,
    },
    Detached(DetachedRun),
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct DetachedRun {
    pub execution_id: ExecutionId,
    pub pid: u32,
    pub log: PathBuf,
    #[serde(flatten)]
    pub delivery: Delivery,
}

impl From<StartedWorkspace> for Launched {
    fn from(started: StartedWorkspace) -> Self {
        let StartedWorkspace {
            operation,
            workspace,
            reused,
            entry,
            warnings,
        } = started;
        Self {
            space: Box::new(Space::from(*workspace)),
            entry,
            warnings,
            start: Started::Preparing { operation, reused },
            machine: None,
            placement: None,
        }
    }
}

impl LaunchMethod {
    pub(super) fn reads_only(&self) -> bool {
        match self {
            Self::LaunchModes { .. } | Self::Entering { .. } => true,
            // It registers the repository of a parent another machine runs.
            Self::Settle { .. } => false,
            Self::Launch { .. } | Self::ReceiveSession { .. } => false,
        }
    }

    pub(super) fn repeatable(&self) -> bool {
        match self {
            Self::LaunchModes { .. } | Self::Entering { .. } => true,
            // It registers the repository of a parent another machine runs.
            Self::Settle { .. } => false,
            Self::Launch { .. } | Self::ReceiveSession { .. } => false,
        }
    }
}

impl LaunchMethod {
    /// A start in an existing space goes to that space's machine. A
    /// creation stays with the caller.
    pub fn forwarding(&self) -> Forwarding {
        match self {
            Self::Launch { .. }
            | Self::Settle { .. }
            | Self::LaunchModes { .. }
            | Self::Entering { .. } => Forwarding::Online,
            Self::ReceiveSession { .. } => Forwarding::Duplex,
        }
    }

    pub fn target(&self) -> Option<Target<'_>> {
        match self {
            Self::Launch { launch }
            | Self::Settle { launch, .. }
            | Self::LaunchModes { launch } => match &launch.in_workspace {
                Some(SpaceChoice::Space(space)) => Some(Target::Space(space)),
                Some(SpaceChoice::Current) | None => None,
            },
            Self::Entering { workspace, .. } => Some(Target::Space(workspace)),
            // The hub sends it to the machine a start goes to.
            Self::ReceiveSession { .. } => None,
        }
    }

    pub fn carried_source(&self) -> Option<&LaunchSource> {
        match self {
            Self::Launch { launch }
            | Self::Settle { launch, .. }
            | Self::LaunchModes { launch } => launch.carried_source(),
            Self::Entering { .. } | Self::ReceiveSession { .. } => None,
        }
    }
}
