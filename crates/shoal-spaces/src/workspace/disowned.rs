//! What Git left of a worktree it disowned, which a removal deletes without
//! Git.
use crate::Spaces;
use crate::daemon::Daemon;
use crate::{
    fsutil::off_runtime,
    git::worktree::{Leftover, left::LeftFiles},
    model::Workspace,
};
use anyhow::Result;
use shoal_daemon_base::ownership::directory_identity;
use std::path::Path;

impl Spaces {
    /// The leftover must be the workspace's: a `.git` link proves it, and
    /// without one the identity of the directory a removal began deleting
    /// must still match.
    pub async fn disowned(&self, workspace: &Workspace, repo: &Path) -> Result<bool> {
        Ok(match crate::inspection::disowned(workspace, repo).await? {
            None => false,
            Some(Leftover::Linked) => true,
            Some(Leftover::Unlinked) => self.holds_removal_directory(workspace).await?,
        })
    }

    /// Read against the branch's commit. `None` while Git knows the
    /// worktree.
    pub async fn left_files(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
    ) -> Result<Option<LeftFiles>> {
        let repo = daemon
            .repositories()
            .repository(crate::repository::Selector::from(workspace.repository_id()))
            .await?;
        if !self.disowned(workspace, &repo.path).await? {
            return Ok(None);
        }
        crate::inspection::read_left(workspace, &repo.path)
            .await
            .map(Some)
    }

    /// Recorded before Git begins deleting the directory, so a later removal
    /// may delete what is left without Git.
    pub async fn record_removal_directory(&self, workspace: &Workspace) -> Result<()> {
        let path = workspace.path.clone();
        let identity = off_runtime::run(move || directory_identity(&path)).await?;
        let id = workspace.id.clone();
        self.store
            .write(move |tx| {
                crate::workspace::record::update(tx, &id, |stored| {
                    stored.removal_directory = Some(identity);
                })
                .map(drop)
            })
            .await
    }

    async fn holds_removal_directory(&self, workspace: &Workspace) -> Result<bool> {
        let id = workspace.id.clone();
        let recorded = self
            .store
            .read(move |db| {
                let stored = shoal_store::workspace_records::stored(db.state(), &id);
                Ok(stored.and_then(|stored| stored.removal_directory))
            })
            .await?;
        let Some(recorded) = recorded else {
            return Ok(false);
        };
        let path = workspace.path.clone();
        // A path that no longer names a directory is not the one recorded.
        off_runtime::run(move || Ok(directory_identity(&path).is_ok_and(|now| now == recorded)))
            .await
    }
}
