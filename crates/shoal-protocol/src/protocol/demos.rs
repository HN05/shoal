use crate::{attaching::Terminal, space_names::SpaceSelector};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{Forwarding, Lifetime, Target};

/// Requests about workspaces' running demos.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DemoMethod {
    /// Running demos, of one workspace or, unscoped, of every workspace.
    ListDemos { workspace: Option<SpaceSelector> },
    /// Ask a workspace's demos to stop: the one named, or every one.
    StopDemos {
        workspace: SpaceSelector,
        name: Option<String>,
    },
    /// Start a demo in a workspace, in place of the running demo of its
    /// name. Answered once the demo runs, with [`super::Body::Demo`], or
    /// once it failed to start.
    StartDemo {
        workspace: SpaceSelector,
        start: crate::demos::Start,
    },
    /// Record the place the worker placing the demo start `launch` opened,
    /// whose screen the start reads should the demo not run.
    RecordDemoPlace {
        workspace: SpaceSelector,
        launch: String,
        place: crate::sessions::Origin,
    },
    /// Record that the worker placing the demo start `launch` failed with
    /// `error`, which that start answers.
    FailDemoStart {
        workspace: SpaceSelector,
        launch: String,
        error: String,
    },
    /// Open a stream to a workspace's running demo `name`, on whichever
    /// machine it runs. Answered with [`super::Body::Demo`], after
    /// which the connection carries the demo's bytes both ways until either
    /// side closes it: one TCP connection's for a `server` or `web` demo,
    /// and [`crate::attaching`] frames for a terminal demo.
    OpenDemoStream {
        workspace: SpaceSelector,
        name: String,
        #[serde(default)]
        terminal: Terminal,
    },
}

impl DemoMethod {
    pub fn lifetime(&self) -> Lifetime {
        match self {
            Self::OpenDemoStream { .. } => Lifetime::Open,
            Self::StartDemo { .. } => Lifetime::Resumed,
            Self::ListDemos { .. }
            | Self::StopDemos { .. }
            | Self::RecordDemoPlace { .. }
            | Self::FailDemoStart { .. } => Lifetime::Reply,
        }
    }
}

impl DemoMethod {
    pub(super) fn reads_only(&self) -> bool {
        match self {
            Self::ListDemos { .. } => true,
            Self::StartDemo { .. }
            | Self::RecordDemoPlace { .. }
            | Self::FailDemoStart { .. }
            | Self::StopDemos { .. }
            | Self::OpenDemoStream { .. } => false,
        }
    }

    pub(super) fn repeatable(&self) -> bool {
        match self {
            // A start sent again finds the start of its launch, and a
            // failure fails only a start still placing.
            Self::ListDemos { .. }
            | Self::StartDemo { .. }
            | Self::RecordDemoPlace { .. }
            | Self::FailDemoStart { .. }
            | Self::OpenDemoStream { .. } => true,
            Self::StopDemos { .. } => false,
        }
    }
}

impl DemoMethod {
    /// A demo runs on its workspace's machine, whose stream carries its
    /// bytes both ways; a start places the demo from the caller's terminal,
    /// and its worker reports to the machine that started it.
    pub fn forwarding(&self) -> Forwarding {
        match self {
            Self::ListDemos { .. } | Self::StopDemos { .. } => Forwarding::Online,
            Self::OpenDemoStream { .. } => Forwarding::Duplex,
            Self::StartDemo { .. } | Self::RecordDemoPlace { .. } | Self::FailDemoStart { .. } => {
                Forwarding::Never
            }
        }
    }

    pub fn target(&self) -> Option<Target<'_>> {
        match self {
            Self::ListDemos {
                workspace: Some(workspace),
            }
            | Self::StartDemo { workspace, .. }
            | Self::RecordDemoPlace { workspace, .. }
            | Self::FailDemoStart { workspace, .. }
            | Self::StopDemos { workspace, .. }
            | Self::OpenDemoStream { workspace, .. } => Some(Target::Space(workspace)),
            Self::ListDemos { workspace: None } => None,
        }
    }
}
