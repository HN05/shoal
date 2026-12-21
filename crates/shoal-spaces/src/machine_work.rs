use shoal_ids::space_ids::SpaceId;
use shoal_protocol::model::SpaceTask;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MachineWork {
    CiJob,
    SeedBuild,
}

impl MachineWork {
    /// The system space's `system` mode denies the processes below it every
    /// permission.
    pub(crate) fn parent(self) -> SpaceId {
        match self {
            Self::CiJob | Self::SeedBuild => SpaceId::system(),
        }
    }
}

impl From<SpaceTask> for MachineWork {
    fn from(task: SpaceTask) -> Self {
        match task {
            SpaceTask::SeedBuild => Self::SeedBuild,
            SpaceTask::CiJob => Self::CiJob,
        }
    }
}

#[cfg(test)]
mod tests;
