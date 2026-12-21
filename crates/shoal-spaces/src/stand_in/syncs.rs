use anyhow::{Result, bail};
use futures_util::future::BoxFuture;
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::model::{CheckoutSync, SyncedRepository};

use crate::daemon::Syncs;
use crate::repository::Selector;

pub(crate) struct Unsynced;

impl Syncs for Unsynced {
    fn checkout_sync(&self, _: &RepositoryId) -> Option<CheckoutSync> {
        Default::default()
    }

    fn fetch_default_branch<'a>(&'a self, _: &'a RepositoryId) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }

    fn default_branch_fresh<'a>(&'a self, _: &'a RepositoryId) -> BoxFuture<'a, bool> {
        Box::pin(async { true })
    }

    fn sync_repository<'a>(&'a self, _: &'a Selector) -> BoxFuture<'a, Result<SyncedRepository>> {
        Box::pin(async { bail!("the stand-in syncs no checkout") })
    }
}
