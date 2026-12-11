//! What [`crate::Model::update`] asks a runtime or the shell to do. Each
//! result comes back as a [`crate::Msg`].
use std::path::PathBuf;

use agent_sessions::Page;
use shoal_ids::{
    agent_session_ids::AgentSessionId, repository_ids::RepositoryId, space_ids::SpaceId,
};
use shoal_protocol::{subscriptions::records::Topic, transcripts::events::FileIdentity};

use crate::{
    replica::ReplicaBatch,
    settings::Settings,
    writes::{Write, WriteId},
};

#[derive(Debug, Clone)]
pub enum Effect {
    /// Work against Shoal, which a runtime runs.
    Daemon(DaemonEffect),
    /// Work of the platform, which the shell runs.
    Shell(ShellEffect),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DaemonEffect {
    /// Subscribe to `topics`, reporting each update as `Msg::Records` and a
    /// lost connection as `Msg::SourceLost`, and subscribe again after a
    /// loss.
    Subscribe { topics: Vec<Topic> },
    /// Subscribe to `repository`'s open items, reporting them as
    /// `Msg::Records` from `Source::open_items` until `StopOpenItems`, and
    /// subscribing again after a loss.
    FollowOpenItems { repository: RepositoryId },
    /// End the subscription to `repository`'s open items.
    StopOpenItems { repository: RepositoryId },
    /// Send `write`, answering with `Msg::WriteAccepted` or
    /// `Msg::WriteRefused`.
    Write { id: WriteId, write: Write },
    /// Read the diff of `space`'s workspace, answering with
    /// `Msg::DiffLoaded`.
    LoadDiff { space: SpaceId, load: LoadId },
    /// List the files attached to `space`, answering with
    /// `Msg::FilesLoaded`.
    LoadFiles { space: SpaceId, load: LoadId },
    /// List the demos running in `space`, answering with
    /// `Msg::DemosLoaded`.
    LoadDemos { space: SpaceId, load: LoadId },
    /// Forward `space`'s demo `name`, which another machine runs, to a
    /// port of this one until `StopForward` or the runtime's end,
    /// answering with `Msg::DemoForwarded` once it serves and again if it
    /// fails.
    ForwardDemo { space: SpaceId, name: String },
    /// End the forward of `space`'s demo `name`.
    StopForward { space: SpaceId, name: String },
    /// Follow the events of `space`'s current session, in place of any
    /// session followed before, until `StopSession`, reporting the session
    /// as `Msg::SessionFollowed`, its events as `Msg::SessionEvents` and a
    /// loss as `Msg::SessionLost`, and following again after a loss.
    FollowSession { space: SpaceId },
    /// End the follow of a session.
    StopSession,
    /// Read a page of a file of `space`'s session, answering with
    /// `Msg::SessionPageRead`.
    ReadSessionPage { space: SpaceId, read: PageRead },
}

/// A page of the file `identity` names of a session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageRead {
    pub session: AgentSessionId,
    pub file: PathBuf,
    pub identity: FileIdentity,
    pub page: Page,
}

/// What tells one read of a panel apart from another of the same space,
/// whose answer may come first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LoadId(u64);

impl LoadId {
    pub(crate) fn new(id: u64) -> Self {
        Self(id)
    }
}

#[derive(Debug, Clone)]
pub enum ShellEffect {
    OpenUrl(String),
    /// Show the terminal `target` in the terminal drawer.
    OpenTerminal(TerminalTarget),
    /// Keep the settings for the next run.
    SaveSettings(Settings),
    /// Write the batch to the client's replica store, for a client without
    /// a daemon of its own.
    Store(Box<ReplicaBatch>),
}

/// A terminal the drawer shows.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TerminalTarget {
    /// The terminal of `space`'s agent, attached as `shoal attach` does.
    Agent { space: SpaceId },
    /// The terminal demo `name` of `space`.
    Demo { space: SpaceId, name: String },
}

impl TerminalTarget {
    /// The space whose terminal it is.
    pub fn space(&self) -> &SpaceId {
        match self {
            Self::Agent { space } | Self::Demo { space, .. } => space,
        }
    }
}
