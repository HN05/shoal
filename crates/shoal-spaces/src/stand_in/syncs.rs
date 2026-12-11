//! The syncs of default branches, for the tests that sync none.
use anyhow::{Result, bail};
use futures_util::future::BoxFuture;
use shoal_daemon_base::Absent;
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::model::{CheckoutSync, SyncedRepository};

use crate::daemon::Syncs;
use crate::repository::Selector;

/// Checkouts that hold what their test put there: nothing syncs them.
pub(crate) struct Unsynced;

impl Syncs for Unsynced {
    fn checkout_sync(&self, _: &RepositoryId) -> Option<CheckoutSync> {
        Default::default()
    }

    fn fetch_default_branch<'a>(
        &'a self,
        repository_id: &'a RepositoryId,
    ) -> BoxFuture<'a, Result<()>> {
        Syncs::fetch_default_branch(&Absent, repository_id)
    }

    /// The stand-in fetches nothing, so a checkout holds what its test put
    /// there.
    fn default_branch_fresh<'a>(&'a self, _: &'a RepositoryId) -> BoxFuture<'a, bool> {
        Box::pin(async { true })
    }

    /// A sync fails, as one without a reachable remote does, so a caller
    /// goes on with the local default branch.
    fn sync_repository<'a>(&'a self, _: &'a Selector) -> BoxFuture<'a, Result<SyncedRepository>> {
        Box::pin(async { bail!("the stand-in syncs no checkout") })
    }
}
