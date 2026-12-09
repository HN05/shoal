//! The workspace's worktree, which is its own.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_ids::space_ids::SpaceId;
use shoal_refs::CommitId;

use super::Recorded;
use crate::daemon::Worktrees;
use crate::git;

impl Worktrees for Recorded {
    fn diff_base<'a>(&'a self, _id: &'a SpaceId) -> BoxFuture<'a, Result<CommitId>> {
        let base = ["merge-base", "main", "HEAD"];
        Box::pin(async move {
            let path = &self.workspace.path;
            Ok(git::run(path, &base).await?.trim().into())
        })
    }
}
