use anyhow::{Context as _, Result};
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::SpaceName;
use shoal_refs::CommitId;

use crate::Spaces;
use crate::daemon::Daemon;
use crate::launches::workspace::pulls::fetch_pull_branch;
use crate::{
    forge::PullRequest,
    git,
    model::{Access, Workspace},
    protocol::{CommitStart, CreationOptions},
    scope::Caller,
    workspace::NewWorkspace,
};

impl Spaces {
    /// The daemon creates it for the request that passed its own checks.
    pub async fn create_reviewer_workspace(
        &self,
        daemon: &dyn Daemon,
        repository: &RepositoryId,
        parent: SpaceId,
        commit: &CommitId,
        name: SpaceName,
    ) -> Result<Workspace> {
        let options = CreationOptions {
            labels: Default::default(),
            name: Some(name),
            skip_setup: true,
            // Not disposable, so a move of the workspace above carries it.
            disposable: false,
            priority: None,
        };
        let start = CommitStart::Revision(Some(commit.to_string()));
        // The reviewer only reads; the daemon still moves its worktree to each
        // new head.
        let new = NewWorkspace {
            options,
            parent,
            access: Access::Read,
            ..Default::default()
        };
        (self.create_commit_workspace_as(daemon, repository.into(), Caller::root(), start, new))
            .await
    }

    pub async fn move_reviewer_workspace(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        commit: &CommitId,
    ) -> Result<()> {
        self.move_job_workspace(daemon, id, commit, None).await
    }

    pub async fn fetch_pull(
        &self,
        daemon: &dyn Daemon,
        repository: &RepositoryId,
        pull: &PullRequest,
    ) -> Result<(CommitId, CommitId)> {
        let selector = crate::repository::Selector::from(repository);
        let (repo, _git) = daemon.repositories().lock_repository(selector).await?;
        let base = fetch_pull_branch(&repo.path, "base", &pull.base).await?;
        let base = git::resolve_commit(&repo.path, &base, git::run_isolated).await?;
        // Only a fork's head needs the ref the forge serves it under; a
        // branch of this repository is fetched as itself.
        let head = match (pull.fork, &pull.head_ref) {
            (true, Some(reference)) => {
                git::fetch::reference(&repo.path, "origin", reference).await?
            }
            _ => {
                let head = fetch_pull_branch(&repo.path, "head", &pull.head).await?;
                git::resolve_commit(&repo.path, &head, git::run_isolated).await?
            }
        };
        anyhow::ensure!(
            pull.head_commit
                .as_ref()
                .is_none_or(|reported| *reported == head),
            "{} moved while its head was fetched; ask again",
            pull.number.selector()
        );
        Ok((head, base))
    }

    pub async fn pull_owner(
        &self,
        repository: &RepositoryId,
        pull: &PullRequest,
    ) -> Result<Option<Workspace>> {
        if pull.fork {
            return (self.pull_workspace(repository, &pull.url, pull.number)).await;
        }
        let owner = self.branch_owner_in(repository, &pull.head).await?;
        match owner {
            Some(owner) => (self.workspace_by_id(&owner).await)
                .map(Some)
                .context("the workspace that owns the PR's branch is gone"),
            None => Ok(None),
        }
    }
}

#[cfg(test)]
mod tests;
