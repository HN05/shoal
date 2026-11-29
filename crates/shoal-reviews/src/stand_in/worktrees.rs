//! The workspace's worktree, which is its own.
use std::path::Path;

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_ids::space_ids::SpaceId;
use shoal_refs::CommitId;

use super::Recorded;
use crate::daemon::Worktrees;
use crate::git;
use crate::model::Workspace;

impl Worktrees for Recorded {
    fn verify_worktree<'a>(&'a self, _workspace: &'a Workspace) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }

    fn head<'a>(&'a self, workspace: &'a Workspace) -> BoxFuture<'a, Result<CommitId>> {
        Box::pin(revision(&workspace.path, &["rev-parse", "HEAD"]))
    }

    fn diff_base<'a>(&'a self, _id: &'a SpaceId) -> BoxFuture<'a, Result<CommitId>> {
        let base = ["merge-base", "main", "HEAD"];
        Box::pin(async move { revision(&self.workspace.path, &base).await })
    }
}

/// The commit Git prints for `args` in `path`.
async fn revision(path: &Path, args: &[&str]) -> Result<CommitId> {
    Ok(git::run(path, args).await?.trim().into())
}
