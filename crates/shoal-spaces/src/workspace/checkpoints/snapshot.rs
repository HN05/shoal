use anyhow::Result;
use shoal_ids::checkpoint_numbers::CheckpointNumber;

use crate::Spaces;
use crate::daemon::Daemon;
use crate::git::checkpoint::{self, Files, Snapshot};
use crate::git::worktree::left::LeftFiles;
use crate::model::{Checkpoint, CheckpointCause, Workspace};
use crate::time::UnixTime;

impl Spaces {
    /// Unnumbered, with its files already kept in a commit.
    pub(super) async fn snapshot(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
        cause: CheckpointCause,
        name: Option<String>,
    ) -> Result<Checkpoint> {
        let settings = daemon.settings().workspace_settings(workspace).await?;
        let restore = &settings.cleanup.restore;
        let max_bytes = cause.capped().then(|| restore.archive_max_bytes());
        let snapshot = self
            .snapshot_files(daemon, workspace, cause, max_bytes)
            .await?;
        let created_at = UnixTime::now();
        Ok(Checkpoint {
            worktree_id: workspace.repository.worktree.id.clone(),
            repository_id: workspace.repository_id().clone(),
            number: CheckpointNumber::default(),
            name,
            cause,
            branch: snapshot.branch,
            head: snapshot.head,
            commit: snapshot.commit,
            files_omitted: snapshot.files_omitted,
            created_at,
            expires_at: created_at + restore.retention(),
        })
    }

    async fn snapshot_files(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
        cause: CheckpointCause,
        max_bytes: Option<u64>,
    ) -> Result<Snapshot> {
        let message = format!("Shoal checkpoint of {}", workspace.name);
        let repo = daemon
            .repositories()
            .repository(crate::repository::Selector::from(workspace.repository_id()))
            .await?;
        if self.disowned(workspace, &repo.path).await?
            && let Some(snapshot) = self
                .snapshot_left(daemon, workspace, &message, cause)
                .await?
        {
            return Ok(snapshot);
        }
        let files = if cause == CheckpointCause::Start
            || crate::inspection::holds_starting_files(workspace).await?
        {
            Files::All
        } else {
            Files::Archivable { max_bytes }
        };
        checkpoint::snapshot(&workspace.path, &message, files).await
    }

    async fn snapshot_left(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
        message: &str,
        cause: CheckpointCause,
    ) -> Result<Option<Snapshot>> {
        let files_omitted = cause != CheckpointCause::Start
            && !self
                .checkpoint_keeps_unsaved_files(daemon, workspace, cause)
                .await?;
        let Some(left) = self.left_files(daemon, workspace).await? else {
            return Ok(None);
        };
        let commit = if !files_omitted
            || self
                .keeps_beside_large_files(daemon, workspace, cause, &left)
                .await?
        {
            left.snapshot(message).await?
        } else {
            left.head().clone()
        };
        Ok(Some(Snapshot {
            files_omitted,
            branch: workspace.branch().cloned(),
            head: left.head().clone(),
            commit,
        }))
    }

    /// Whether a checkpoint keeps the files `left` beside untracked ones too
    /// large for it, as a live worktree's does.
    async fn keeps_beside_large_files(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
        cause: CheckpointCause,
        left: &LeftFiles,
    ) -> Result<bool> {
        let Some(unsaved) = left.unsaved().await? else {
            return Ok(false);
        };
        Ok(!unsaved.large_files.is_empty()
            && (self.within_archive_limit(daemon, workspace, cause, unsaved.bytes)).await?)
    }
}
