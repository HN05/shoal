use anyhow::{Context as _, Result, ensure};
use shoal_daemon_base::callers::reach::Question;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::SpaceSelector;
use shoal_store::space_records::PreviousDirectory;

use crate::Spaces;
use crate::daemon::Daemon;
use crate::model::{
    DirectoryChange, DirectoryTarget, Repository, Space, WorktreeRef, WorktreeSelector,
};
use crate::repository::Selector;
use crate::scope::{Caller, unreached_worktree};

enum Destination {
    Worktree(WorktreeRef),
    Checkout(Repository),
}

impl Spaces {
    pub async fn change_directory_for(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        to: DirectoryTarget,
    ) -> Result<DirectoryChange> {
        let destination = self.destination(daemon, caller, to).await?;
        let agent = self.running_agent(daemon, &caller.space_id).await?;
        match asking_agent(caller.execution_id(), agent) {
            Some(agent) => {
                let space = self.space(&SpaceSelector::id(&caller.space_id)).await?;
                self.move_space(daemon, &space, agent, destination).await
            }
            None => Ok(DirectoryChange::Enters {
                path: match destination {
                    Destination::Worktree(worktree) => worktree.path,
                    Destination::Checkout(repository) => repository.path,
                },
            }),
        }
    }

    async fn destination(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        to: DirectoryTarget,
    ) -> Result<Destination> {
        let repository = match to {
            DirectoryTarget::Worktree(selector) => {
                return self.entered_worktree(daemon, caller, &selector).await;
            }
            DirectoryTarget::Checkout(Some(selector)) => selector,
            DirectoryTarget::Checkout(None) => {
                Selector::from(self.own_repository(&caller.space_id).await?)
            }
            DirectoryTarget::Previous => match self.previous_directory(&caller.space_id)? {
                PreviousDirectory::Worktree(id) => {
                    let selector = WorktreeSelector::Id(id);
                    return self.entered_worktree(daemon, caller, &selector).await;
                }
                PreviousDirectory::Checkout => {
                    Selector::from(self.own_repository(&caller.space_id).await?)
                }
            },
        };
        Ok(Destination::Checkout(
            daemon.repositories().repository(repository).await?,
        ))
    }

    /// The worktree `selector` names, which the caller reads.
    async fn entered_worktree(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        selector: &WorktreeSelector,
    ) -> Result<Destination> {
        let worktree = self.selected_worktree(selector)?;
        (daemon.coordination())
            .ensure_worktree(
                daemon.coordination_daemon(),
                caller,
                &worktree.id,
                Question::Read,
                unreached_worktree(&worktree.label()),
            )
            .await?;
        Ok(Destination::Worktree(worktree))
    }

    fn previous_directory(&self, space: &SpaceId) -> Result<PreviousDirectory> {
        let state = self.store.state();
        let row = shoal_store::spaces::space(&state, space).context("the space is gone")?;
        (row.record.previous_directory.clone()).with_context(|| {
            format!(
                "{} has not changed its directory, so shoal cd - has nowhere to go back to",
                row.record.name
            )
        })
    }

    async fn own_repository(&self, space: &SpaceId) -> Result<RepositoryId> {
        ensure!(
            *space != SpaceId::root(),
            "you work in no repository of your own; name one, as r3"
        );
        let space = self.space(&SpaceSelector::id(space)).await?;
        let repository = space.repository_id().cloned();
        repository.with_context(|| {
            format!(
                "{} has no repository of its own; name one, as r3",
                space.name
            )
        })
    }

    async fn move_space(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        agent: ExecutionId,
        destination: Destination,
    ) -> Result<DirectoryChange> {
        let worktree = match destination {
            Destination::Worktree(worktree) => Some(worktree),
            Destination::Checkout(repository) => {
                ensure!(
                    space.repository_id() == Some(&repository.id),
                    "{} moves only into its own repository's checkout, which shoal cd r enters",
                    space.name
                );
                None
            }
        };
        let id = worktree.as_ref().map(|worktree| worktree.id.clone());
        (self.change_directory(daemon, &space.id, agent, id)).await?;
        Ok(DirectoryChange::Moves {
            number: space.number,
            name: space.name.clone(),
            worktree,
        })
    }
}

/// Only the space's running agent moves the space; a shell or a command
/// the agent runs enters the directory.
fn asking_agent(caller: Option<&ExecutionId>, agent: Option<ExecutionId>) -> Option<ExecutionId> {
    agent.filter(|agent| caller == Some(agent))
}

#[cfg(test)]
mod tests;
