//! The workspaces reviewers run in: each at the commit it reviews, without
//! a branch or setup, holding nothing worth keeping. See
//! `docs/design/reviews.md`.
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
    model::Workspace,
    protocol::{CommitStart, CreationOptions},
    scope::Caller,
};

impl Spaces {
    /// Create a reviewer's workspace named `name` at `commit` of
    /// `repository`, below `parent`. The daemon
    /// creates it for the request that passed its own checks.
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
        let parent = (parent, Caller::root());
        (self.create_commit_workspace(daemon, repository.into(), parent, start, options)).await
    }

    /// Move the reviewer's workspace `id` to `commit`, which its repository
    /// has.
    pub async fn move_reviewer_workspace(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        commit: &CommitId,
    ) -> Result<()> {
        self.move_job_workspace(daemon, id, commit, None).await
    }

    /// Fetch `pull`'s head and base branch from `origin` into `repository`:
    /// the head's commit and the base's.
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

    /// The workspace of `repository` whose reviews are `pull`'s: the one
    /// that owns its head branch, or for a fork's, the one at a commit made
    /// for or linked to it.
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
