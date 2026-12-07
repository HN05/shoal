//! No lease of a repository's checkout or pools.
use anyhow::Result;
use shoal_ids::repository_ids::RepositoryId;
use shoal_store::{Read, Write};

use crate::daemon::LeaseRecords;

/// No workspace borrows a checkout, and no repository has a pool.
pub(super) struct NoLeases;

impl LeaseRecords for NoLeases {
    fn ensure_no_external_leases(&self, _: &Read<'_>, _: &RepositoryId) -> Result<()> {
        Ok(())
    }

    fn borrowed(&self, _: &Read<'_>, _: &RepositoryId) -> Result<bool> {
        Ok(false)
    }

    fn checkout_leased(&self, _: &Read<'_>, _: &RepositoryId) -> Result<bool> {
        Ok(false)
    }

    fn forget_repository_pools(&self, _: &Write<'_>, _: &RepositoryId) -> Result<()> {
        Ok(())
    }
}
