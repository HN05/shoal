//! No file other subsystems keep in a repository's directory.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_protocol::model::Repository;

use crate::daemon::KeptFiles;

/// No other subsystem keeps a file in any repository's directory.
pub(super) struct NoKeptFiles;

impl KeptFiles for NoKeptFiles {
    fn delete_kept_files<'a>(&'a self, _: &'a Repository) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }
}
