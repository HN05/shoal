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
    Daemon(DaemonEffect),
    Shell(ShellEffect),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DaemonEffect {
    Subscribe { topics: Vec<Topic> },
    FollowOpenItems { repository: RepositoryId },
    StopOpenItems { repository: RepositoryId },
    Write { id: WriteId, write: Write },
    LoadDiff { space: SpaceId, load: LoadId },
    LoadFiles { space: SpaceId, load: LoadId },
    LoadDemos { space: SpaceId, load: LoadId },
    ForwardDemo { space: SpaceId, name: String },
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
    OpenTerminal(TerminalTarget),
    SaveSettings(Settings),
    Store(Box<ReplicaBatch>),
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TerminalTarget {
    Agent { space: SpaceId },
    Demo { space: SpaceId, name: String },
}

impl TerminalTarget {
    pub fn space(&self) -> &SpaceId {
        match self {
            Self::Agent { space } | Self::Demo { space, .. } => space,
        }
    }
}
