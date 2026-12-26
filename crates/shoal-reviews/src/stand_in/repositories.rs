use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_protocol::repository::Selector;

use super::Recorded;
use crate::daemon::Repositories;
use crate::model::Repository;

/// The workspace's repository, whose objects its worktree shares.
impl Repositories for Recorded {
    fn select_repository(&self, _selector: Selector) -> BoxFuture<'_, Result<Repository>> {
        let path = &self.workspace.path;
        let repository = shoal_protocol::test_support::repository("repo", path);
        Box::pin(async move { Ok(repository) })
    }
}
