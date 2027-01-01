use anyhow::{Context as _, Result};
use futures_util::{StreamExt as _, stream};
use shoal_core::removal::{Inspection, InspectionPolicy};
use shoal_protocol::{
    hub::Member,
    model::{
        HeldWorktreeWork, RepositoryRemoval, RepositoryRemovalPreview, Space, SpaceWork, Workspace,
        WorktreeWork,
    },
    protocol::{Body, Operation, RepositoryMethod},
    repository::Selector,
    space_names::SpaceSelector,
};
use shoal_repositories::ForeignWorktrees;

use super::{Manager, scope::Caller};

const PREVIEW_CONCURRENCY: usize = 4;

impl Manager {
    pub(super) async fn remove_repository(
        &self,
        selector: Selector,
        machine: Option<&str>,
        force: bool,
        caller: &Caller,
    ) -> Result<RepositoryRemoval> {
        if let Some(machine) = self.hub.other_machine(self, machine).await? {
            let method = RepositoryMethod::RemoveRepository {
                repository: selector,
                machine: None,
                force,
            };
            let body = (self.ask_other_machine(&machine, method, caller).await)
                .with_context(|| format!("remove the repository on machine {}", machine.name))?;
            return RepositoryRemoval::try_from(body);
        }
        let shared = (self.repositories.repository(selector.clone()).await?)
            .shared_url
            .is_some();
        let foreign_worktrees = ForeignWorktrees::forced(force);
        let removal = (self.repositories.remove(self, selector, foreign_worktrees)).await?;
        if shared {
            self.hub.shared_repositories_changed();
        }
        Ok(removal)
    }

    pub(super) async fn preview_repository_removal(
        &self,
        selector: Selector,
        machine: Option<&str>,
        force: bool,
        caller: &Caller,
    ) -> Result<RepositoryRemovalPreview> {
        if let Some(machine) = self.hub.other_machine(self, machine).await? {
            let method = RepositoryMethod::PreviewRepositoryRemoval {
                repository: selector,
                machine: None,
                force,
            };
            let body = self.ask_other_machine(&machine, method, caller).await?;
            return RepositoryRemovalPreview::try_from(body);
        }
        let repository = self.repositories.repository(selector).await?;
        let foreign_worktrees = (self.repositories)
            .worktrees_outside_shoal(&repository)
            .await?;
        let refusal = ForeignWorktrees::forced(force).refusal(&repository, &foreign_worktrees);
        let of_repository = (self.spaces.present_spaces(self).await?.into_iter())
            .filter(|space| space.repository_id() == Some(&repository.id));
        let mut held = self.spaces.held_worktrees().await?;
        held.retain(|worktree| worktree.repository_id() == &repository.id);
        let spaces = (stream::iter(of_repository))
            .map(|space| {
                let holds = (held.iter())
                    .filter(|worktree| worktree.id == space.id)
                    .cloned()
                    .collect();
                self.space_work(space, holds)
            })
            .buffered(PREVIEW_CONCURRENCY)
            .collect()
            .await;
        Ok(RepositoryRemovalPreview {
            repository,
            spaces,
            foreign_worktrees,
            refusal,
        })
    }

    async fn ask_other_machine(
        &self,
        machine: &Member,
        method: RepositoryMethod,
        caller: &Caller,
    ) -> Result<Body> {
        let operation = Operation::Repository(method);
        (self.hub.ask_machine(self, machine, operation, caller)).await
    }

    async fn space_work(&self, space: Space, held: Vec<Workspace>) -> SpaceWork {
        let work = match space.worktree() {
            Some(_) => {
                let selector = SpaceSelector::id(&space.id);
                let inspected =
                    self.spaces
                        .check_removal(self, &selector, InspectionPolicy::GitOnly);
                lost_work(inspected.await)
            }
            None => None,
        };
        let mut held_work = Vec::new();
        for worktree in held {
            let path = worktree.path.clone();
            let inspected =
                (self.spaces).check_removal_of(self, worktree, InspectionPolicy::GitOnly);
            let work = lost_work(inspected.await);
            held_work.push(HeldWorktreeWork { path, work });
        }
        SpaceWork {
            space: space.space_ref(),
            number: space.number,
            work,
            held: held_work,
        }
    }
}

fn lost_work(inspected: Result<Inspection>) -> Option<WorktreeWork> {
    (inspected.ok()).map(|inspection| WorktreeWork {
        dirty: inspection.check.dirty,
        unpushed_commits: inspection.check.unpushed_commits,
    })
}

#[cfg(test)]
mod tests;
