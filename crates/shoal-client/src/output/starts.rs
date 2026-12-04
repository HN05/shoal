//! What a start prints: the agent it launched or queued, the place it handed
//! the start to, or the space it opened.
use shoal_protocol::{
    hub::placement::Decision,
    model::{QueueEntry, Space, Workspace},
    protocol::{Launched, PooledLaunch},
};

use crate::output::{
    resume::{Queued, Resumable, StoppedCommands},
    spaces::StartedBeside,
};

crate::output::one_of! {
    /// What a command that starts an agent or opens a space prints.
    #[expect(clippy::large_enum_variant, reason = "a command prints one of them once")]
    pub enum Started {
        Launched(Launched),
        Beside(StartedBeside),
        Queued(QueueEntry),
        Space(Space),
        Placement(Decision),
        Pooled(PooledLaunch),
    }
}

/// A workspace prints as the space it is, which a chat also is.
impl From<Workspace> for Started {
    fn from(workspace: Workspace) -> Self {
        Self::Space(workspace.into())
    }
}

crate::output::one_of! {
    /// What `shoal start` prints: what it started, or what resuming the
    /// stopped agent that it resumes in place of a new one printed.
    #[expect(clippy::large_enum_variant, reason = "a command prints one of them once")]
    pub enum Start {
        Started(Started),
        Resumed(Queued),
        Commands(StoppedCommands),
        Resumable(Resumable),
    }
}

/// An attach that resumes the agent a start chose prints its queue entry, as
/// the start would.
impl From<QueueEntry> for Start {
    fn from(entry: QueueEntry) -> Self {
        Self::Started(entry.into())
    }
}
