//! Only Shoal's bookkeeping enforces these semaphores and locks.
mod acquire;
mod catalog;
mod freeing;
pub(crate) mod records;
mod release;
mod repositories;
mod usage;

pub use records::{forget_repository_pools, holding_workspaces, leases, pool_holders};
pub use repositories::{borrowed, checkout_leased, ensure_no_external_leases};
pub use shoal_protocol::resources::{
    Catalog, CatalogPool, Definition, LockMode, Overview, PoolStatus, RepositoryView,
    ResourceConfig, ResourceKind, ResourceLease, ResourceRequest, ResourceStatus, Scope,
    definitions,
};

#[cfg(any(test, feature = "test-support"))]
pub fn record_granted(
    tx: &shoal_store::Write<'_>,
    lease: &ResourceLease,
    definition: &Definition,
) -> anyhow::Result<()> {
    records::save_definition(tx, &lease.scope, &lease.pool, definition);
    records::put_lease(tx, lease)
}

#[cfg(any(test, feature = "test-support"))]
pub fn forget_granted(tx: &shoal_store::Write<'_>, lease: &ResourceLease) -> bool {
    records::remove_lease(tx, &lease.workspace_id, &lease.pool, &lease.name)
}

#[cfg(test)]
mod tests;
