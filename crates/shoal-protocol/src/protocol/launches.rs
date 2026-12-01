//! Requests that launch agents, and what a launch answers.
use std::path::PathBuf;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::execution_ids::ExecutionId;

use super::{Forwarding, Lifetime, Target, operations::StartedWorkspace};
use crate::launches::{SpaceChoice, settling::Dialogue};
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
    /// Refuse what the daemon would refuse of the new workspace `launch`
    /// starts in, settling it as [`Self::Launch`] does until that would
    /// create or fetch anything. What a picker has yet to choose stays
    /// unset. Answers with [`super::Body::CheckedLaunch`], the workspace
    /// that already has the branch it names, if any.
    CheckLaunch { launch: Box<Launch> },
    /// [`Self::CheckLaunch`] for a creation, which starts no agent, so the
    /// agent of an existing workspace it opens refuses nothing.
    CheckCreation { launch: Box<Launch> },
    /// The modes `launch` may start in, each with the space it starts, as
    /// the machine it starts on defines them. Answers with
    /// [`super::Body::LaunchModes`].
    LaunchModes { launch: Box<Launch> },
    /// The mode the labels of the issue or PR `launch` names call for
    /// among the modes it may start in that fit its other arguments, which
    /// a launch that names no mode takes. Answers with
    /// [`super::Body::LabelledMode`].
    LabelledMode { launch: Box<Launch> },
    /// Register the repository of the space `launch` goes below, which
    /// another machine runs, as a clone of the URL that machine reports.
    /// A client then settles the rest of the start in that repository.
    /// Refuses first what the launch would refuse there.
    TakeParentRepository { launch: Box<Launch> },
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
}

impl LaunchMethod {
    pub fn lifetime(&self) -> Lifetime {
        match self {
            // A launch whose agent an app runs waits for the worker that
            // starts it.
            Self::Launch { .. } => Lifetime::Open,
            // It takes the files the caller writes.
            Self::ReceiveSession { .. } => Lifetime::Open,
            Self::Settle { .. }
            | Self::CheckLaunch { .. }
            | Self::CheckCreation { .. }
            | Self::LaunchModes { .. }
            | Self::LabelledMode { .. }
            | Self::TakeParentRepository { .. } => Lifetime::Reply,
        }
    }
}

/// The space a launch started its agent in, a workspace or a chat, and how
/// that agent started.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct Launched {
    /// The space's record as the launch created or found it, before its
    /// agent runs.
    pub space: Box<Space>,
    /// Its agent's entry in the agent queue while the agent waits there;
    /// none once it runs, or when the launch starts no agent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry: Option<Box<QueueEntry>>,
    /// What recording, linking or assigning its issue warned of, which its
    /// starter receives.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
    pub start: Started,
    /// The machine that started it, when another than the caller's did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<String>,
    /// Where the hub placed a start that named no machine, and why.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub placement: Option<crate::hub::placement::Decision>,
    /// Whether it waits in the hub's pool until a machine claims it, as no
    /// machine started it now.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unplaced: bool,
}

/// How a launch started its agent, with what only that kind of start
/// reports.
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
    /// As the worker of an existing workspace.
    Worker,
    /// In a new chat whose agent waits in the queue behind `waiting`
    /// entries, this one included, or which the queue starts in a
    /// background place, as its entry says.
    Queued { waiting: usize },
    /// In a new chat whose agent an app runs detached.
    Detached(DetachedRun),
}

/// An agent session an app runs detached: its execution, process and log,
/// and how its first message reached it.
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
            unplaced: false,
        }
    }
}

impl LaunchMethod {
    pub(super) fn reads_only(&self) -> bool {
        match self {
            Self::CheckLaunch { .. }
            | Self::CheckCreation { .. }
            | Self::LaunchModes { .. }
            | Self::LabelledMode { .. } => true,
            // It registers the repository of a parent another machine runs.
            Self::Settle { .. } => false,
            Self::Launch { .. }
            | Self::TakeParentRepository { .. }
            | Self::ReceiveSession { .. } => false,
        }
    }

    pub(super) fn repeatable(&self) -> bool {
        match self {
            Self::CheckLaunch { .. }
            | Self::CheckCreation { .. }
            | Self::LaunchModes { .. }
            | Self::LabelledMode { .. } => true,
            // It registers the repository of a parent another machine runs.
            Self::Settle { .. } => false,
            Self::Launch { .. }
            | Self::TakeParentRepository { .. }
            | Self::ReceiveSession { .. } => false,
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
            | Self::CheckLaunch { .. }
            | Self::LaunchModes { .. }
            | Self::LabelledMode { .. } => Forwarding::Online,
            Self::ReceiveSession { .. } => Forwarding::Duplex,
            Self::CheckCreation { .. } | Self::TakeParentRepository { .. } => Forwarding::Never,
        }
    }

    pub fn target(&self) -> Option<Target<'_>> {
        match self {
            Self::Launch { launch }
            | Self::Settle { launch, .. }
            | Self::CheckLaunch { launch }
            | Self::CheckCreation { launch }
            | Self::LaunchModes { launch }
            | Self::LabelledMode { launch }
            | Self::TakeParentRepository { launch } => match &launch.in_workspace {
                Some(SpaceChoice::Space(space)) => Some(Target::Space(space)),
                Some(SpaceChoice::Current) | None => None,
            },
            // The hub sends it to the machine a start goes to.
            Self::ReceiveSession { .. } => None,
        }
    }
}
