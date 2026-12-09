use anyhow::Result;
use shoal_ids::repository_ids::RepositoryId;

use crate::model::{Repository, Workspace};

#[derive(Debug, Clone)]
pub struct LaunchState {
    pub repositories: Vec<Repository>,
    pub workspaces: Vec<Workspace>,
    pub parent: SpaceRepository,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpaceRepository {
    Without,
    Registered(RepositoryId),
    Unregistered,
}

impl SpaceRepository {
    pub fn registered(self) -> Option<RepositoryId> {
        match self {
            Self::Registered(id) => Some(id),
            Self::Without | Self::Unregistered => None,
        }
    }

    pub fn here(self) -> Result<Option<RepositoryId>> {
        match self {
            Self::Registered(id) => Ok(Some(id)),
            Self::Without => Ok(None),
            Self::Unregistered => anyhow::bail!(
                "the space this start goes below runs on another machine, in a repository this machine has not registered"
            ),
        }
    }
}
