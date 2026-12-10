//! A reviewer's workspace `reviewer`, which shares the fixture's worktree
//! and never moves; PRs are never fetched.
use anyhow::{Result, bail};
use futures_util::future::BoxFuture;
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_refs::CommitId;

use super::Recorded;
use crate::daemon::{NewReviewer, ReviewerSpaces};
use crate::forge::PullRequest;
use crate::model::Workspace;

impl ReviewerSpaces for Recorded {
    fn create_reviewer<'a>(&'a self, _new: &'a NewReviewer) -> BoxFuture<'a, Result<Workspace>> {
        let reviewer = shoal_protocol::test_support::workspace(
            "reviewer",
            "repo",
            "reviewer",
            &self.workspace.path,
        );
        Box::pin(async move { Ok(reviewer) })
    }

    fn move_reviewer<'a>(
        &'a self,
        _space: &'a SpaceId,
        _commit: &'a CommitId,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }

    fn fetch_pull<'a>(
        &'a self,
        _repository: &'a RepositoryId,
        pull: &'a PullRequest,
    ) -> BoxFuture<'a, Result<(CommitId, CommitId)>> {
        Box::pin(async move { bail!("the fixture fetches no PR, such as {}", pull.url) })
    }
}
