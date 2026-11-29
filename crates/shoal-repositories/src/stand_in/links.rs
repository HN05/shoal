//! Links whose proposals keep no file.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_protocol::model::Repository;

use crate::daemon::Links;

/// No proposal keeps a file in any repository's directory.
pub(super) struct NoProposals;

impl Links for NoProposals {
    fn delete_proposal_files<'a>(&'a self, _: &'a Repository) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }
}
