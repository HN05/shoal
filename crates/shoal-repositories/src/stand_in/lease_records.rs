use anyhow::Result;
use shoal_ids::repository_ids::RepositoryId;
use shoal_store::{State, Write};

use crate::daemon::LeaseRecords;

pub(super) struct NoLeases;

impl LeaseRecords for NoLeases {
    fn ensure_no_external_leases(&self, _: &State, _: &RepositoryId) -> Result<()> {
        Ok(())
    }

    fn borrowed(&self, _: &State, _: &RepositoryId) -> bool {
        false
    }

    fn checkout_leased(&self, _: &State, _: &RepositoryId) -> bool {
        false
    }

    fn forget_repository_pools(&self, _: &Write<'_>, _: &RepositoryId) -> Result<()> {
        Ok(())
    }
}
