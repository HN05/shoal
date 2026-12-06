//! Where the work the machine starts by itself goes, as
//! [The system space](../../../docs/design/spaces.md#the-system-space)
//! says.
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::model::SpaceTask;

/// Work the machine starts by itself, which no party asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MachineWork {
    /// A CI job's task space while it waits, then its disposable
    /// workspace.
    CiJob,
    /// A seed build's task space.
    SeedBuild,
}

impl MachineWork {
    /// The space it goes below: the system space, whose `system` mode
    /// denies the processes below it every permission.
    pub(crate) fn parent(self) -> SpaceId {
        match self {
            Self::CiJob | Self::SeedBuild => SpaceId::system(),
        }
    }
}

impl From<SpaceTask> for MachineWork {
    /// The work a task's space stands for.
    fn from(task: SpaceTask) -> Self {
        match task {
            SpaceTask::SeedBuild => Self::SeedBuild,
            SpaceTask::CiJob => Self::CiJob,
        }
    }
}

#[cfg(test)]
mod tests;
