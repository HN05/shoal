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

impl From<Workspace> for Started {
    fn from(workspace: Workspace) -> Self {
        Self::Space(workspace.into())
    }
}

crate::output::one_of! {
    #[expect(clippy::large_enum_variant, reason = "a command prints one of them once")]
    pub enum Start {
        Started(Started),
        Resumed(Queued),
        Commands(StoppedCommands),
        Resumable(Resumable),
    }
}

impl From<QueueEntry> for Start {
    fn from(entry: QueueEntry) -> Self {
        Self::Started(entry.into())
    }
}
