//! What may hold a resource lease: a space while it runs code on the machine,
//! as [the leases' design](../../../docs/design/leases.md) says.
use anyhow::Result;
use shoal_core::config::{Config, Effective};
use shoal_ids::{
    repository_ids::RepositoryId,
    space_ids::{SpaceId, SpaceNumber},
};
use shoal_protocol::space_names::SpaceName;

use crate::{
    daemon::Daemon,
    model::{Space, Workspace},
};

/// A workspace, or the task space a claimed CI job runs in. A chat runs no
/// code on the machine, so it holds none.
pub(crate) enum Holder {
    Workspace(Workspace),
    /// The task space of a CI job running without a worktree, which no
    /// resource hook runs in.
    Job(Space),
}

impl Holder {
    /// `space` as a holder: a selection yields a task space only while a
    /// claimed CI job runs in it.
    pub(crate) fn of(space: Space) -> Result<Self> {
        match space.into_workspace() {
            Ok(workspace) => Ok(Self::Workspace(workspace)),
            Err(space) if space.task().is_some() => Ok(Self::Job(space)),
            Err(chat) => Err(shoal_protocol::target_checks::no_worktree(&chat)),
        }
    }

    pub(crate) fn id(&self) -> &SpaceId {
        match self {
            Self::Workspace(workspace) => &workspace.id,
            Self::Job(space) => &space.id,
        }
    }

    pub(crate) fn name(&self) -> &SpaceName {
        match self {
            Self::Workspace(workspace) => &workspace.name,
            Self::Job(space) => &space.name,
        }
    }

    pub(crate) fn number(&self) -> SpaceNumber {
        match self {
            Self::Workspace(workspace) => workspace.number,
            Self::Job(space) => space.number,
        }
    }

    pub(crate) fn repository_id(&self) -> Option<&RepositoryId> {
        match self {
            Self::Workspace(workspace) => Some(workspace.repository_id()),
            Self::Job(space) => space.repository_id(),
        }
    }

    /// The workspace whose hooks run around its leases; none for a job's
    /// task space.
    pub(crate) fn workspace(&self) -> Option<&Workspace> {
        match self {
            Self::Workspace(workspace) => Some(workspace),
            Self::Job(_) => None,
        }
    }

    /// Its settings after every layer, over the global `config`.
    pub(crate) async fn settings(&self, daemon: &dyn Daemon, config: &Config) -> Result<Effective> {
        match self {
            Self::Workspace(workspace) => daemon.settings().settings(config, workspace).await,
            Self::Job(space) => daemon.settings().space_settings(config, space).await,
        }
    }
}

#[cfg(test)]
mod tests;
