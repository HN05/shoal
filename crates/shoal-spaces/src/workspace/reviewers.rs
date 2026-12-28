use anyhow::{Context as _, Result};
use shoal_daemon_base::gates::{Gate, REVIEW_WAIT};
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::SpaceName;
use shoal_refs::CommitId;

use crate::Spaces;
use crate::daemon::Daemon;
use crate::launches::workspace::pulls::fetch_pull_branch;
use crate::workspace::creation::pending::PendingMove;
use crate::{
    config::modes::ModeName,
    forge::PullRequest,
    git,
    model::{Access, Repository, Workspace},
    protocol::{CommitStart, CreationOptions},
    workspace::NewWorkspace,
};

/// How a move of a reviewer's workspace to a new commit went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReviewerMove {
    Moved,
    /// Its worktree is being created, which holds the move off until it ends.
    Creating,
}

impl Spaces {
    async fn lock_for_review(
        &self,
        daemon: &dyn Daemon,
        repository: &RepositoryId,
    ) -> Result<(Repository, Gate)> {
        let lock = daemon.repositories().lock_repository(repository.into());
        tokio::time::timeout(REVIEW_WAIT, lock).await.with_context(|| {
            let gate = self.gates.git_contention(repository);
            let seconds = REVIEW_WAIT.as_secs();
            format!("review waited {seconds} seconds for the repository's {gate}. Check shoal review ls before retrying")
        })?
    }

    /// The daemon records it for the request that passed its own checks. Its
    /// worktree waits for the preparation its reviewer's launch begins, so the
    /// request never waits for the creation, such as for a seed build.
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
        let outputs = super::outputs::of_mode(daemon, repository, &ModeName::REVIEW).await?;
        // The reviewer only reads; the daemon still moves its worktree to each
        // new head.
        let new = NewWorkspace {
            options,
            parent,
            access: Access::Read,
            pending: true,
            outputs,
            ..Default::default()
        };
        self.ensure_parent_repository(daemon, &repository.into(), &new.parent)
            .await?;
        let (repo, git) = self.lock_for_review(daemon, repository).await?;
        self.create_at_start(daemon, &repo, start, new, git).await
    }

    /// One whose worktree is still pending starts at `commit` once created.
    /// A creation under way holds the move off until it ends.
    pub async fn move_reviewer_workspace(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        commit: &CommitId,
    ) -> Result<ReviewerMove> {
        let mut workspace = self.workspace_by_id(id).await?;
        if workspace.checkout.is_pending() {
            match self.move_pending_commit(&workspace, commit).await? {
                PendingMove::Moved => return Ok(ReviewerMove::Moved),
                PendingMove::Creating => return Ok(ReviewerMove::Creating),
                PendingMove::Created => workspace = self.workspace_by_id(id).await?,
            }
        }
        let locked = self
            .lock_for_review(daemon, workspace.repository_id())
            .await?;
        self.move_locked_workspace(daemon, locked, &workspace, commit, None)
            .await?;
        Ok(ReviewerMove::Moved)
    }

    /// Whether the worktree of the reviewer's workspace `id` is being created.
    pub async fn reviewer_creating(&self, id: &SpaceId) -> Result<bool> {
        self.creating(&self.workspace_by_id(id).await?).await
    }

    pub async fn fetch_pull(
        &self,
        daemon: &dyn Daemon,
        repository: &RepositoryId,
        pull: &PullRequest,
    ) -> Result<(CommitId, CommitId)> {
        let (repo, _git) = self.lock_for_review(daemon, repository).await?;
        let base = fetch_pull_branch(&repo, "base", &pull.base).await?;
        let base = git::resolve_commit(&repo.path, &base, git::run_isolated).await?;
        // Only a fork's head needs the ref the forge serves it under; a
        // branch of this repository is fetched as itself.
        let head = match (pull.fork, &pull.head_ref) {
            (true, Some(reference)) => {
                git::fetch::reference(&repo.path, "origin", reference).await?
            }
            _ => {
                let head = fetch_pull_branch(&repo, "head", &pull.head).await?;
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
