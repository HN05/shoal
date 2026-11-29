//! Workspaces that own their worktrees.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::Absent;
use shoal_protocol::model::Workspace;

use crate::daemon::Worktrees;

/// Every workspace's worktree is verifiably its own.
pub(super) struct Owned;

impl Worktrees for Owned {
    fn ensure_movable_workspace<'a>(&'a self, _: &'a Workspace) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }

    fn record_moved_worktree<'a>(&'a self, workspace: &'a Workspace) -> BoxFuture<'a, Result<()>> {
        Absent.record_moved_worktree(workspace)
    }
}
