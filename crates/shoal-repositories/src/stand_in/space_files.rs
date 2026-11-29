//! Spaces that keep no file in a repository's directory.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_protocol::model::Repository;

use crate::daemon::SpaceFiles;

/// No space fetched or attached a file kept in a repository's directory.
pub(super) struct NoFiles;

impl SpaceFiles for NoFiles {
    fn delete_repository_fetched<'a>(&'a self, _: &'a Repository) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }

    fn delete_repository_files<'a>(&'a self, _: &'a Repository) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }
}
