//! Cooperative semaphores and reader/writer locks; only Shoal bookkeeping is enforced.
mod acquire;
mod catalog;
mod freeing;
mod records;
mod release;
mod repositories;
mod usage;

pub use records::{forget_repository_pools, holding_workspaces, leases, row_acquirer};
pub use repositories::{borrowed, ensure_no_external_leases};
pub use shoal_protocol::resources::{
    Catalog, CatalogPool, Definition, LockMode, Overview, PoolStatus, RepositoryView,
    ResourceConfig, ResourceKind, ResourceLease, ResourceRequest, ResourceStatus, Scope,
    definitions,
};

/// Record `lease` as granted, with the checkout it borrows, through the
/// writers a grant uses, as the daemon's tests seed one.
#[cfg(feature = "test-support")]
pub fn record_granted(db: &shoal_store::Write<'_>, lease: &ResourceLease) -> anyhow::Result<()> {
    records::insert_lease(db, lease)?;
    repositories::record(db, lease)
}

#[cfg(test)]
mod tests;
