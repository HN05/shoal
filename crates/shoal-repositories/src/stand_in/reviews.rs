//! No local review.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_ids::repository_ids::RepositoryId;

use crate::daemon::Reviews;

/// No review runs, waits or left processes in any repository.
pub(super) struct NoReviews;

impl Reviews for NoReviews {
    fn ensure_no_reviews_in<'a>(&'a self, _: &'a RepositoryId) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }

    fn stop_reviews<'a>(&'a self, _: &'a RepositoryId) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }

    fn ensure_no_review_runs_left<'a>(&'a self, _: &'a RepositoryId) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }
}
