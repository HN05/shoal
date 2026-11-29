//! No CI runner.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_protocol::model::Repository;

use crate::daemon::Runner;

/// No repository has a runner to delete.
pub(super) struct NoRunners;

impl Runner for NoRunners {
    fn delete_runner_of_removed<'a>(&'a self, _: &'a Repository) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }
}
