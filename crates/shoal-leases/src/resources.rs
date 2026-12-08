//! Cooperative semaphores and reader/writer locks; only Shoal bookkeeping is enforced.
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

/// Record `lease` as granted from its pool's `definition`, through the
/// writers a grant uses, as the daemon's tests seed one.
#[cfg(any(test, feature = "test-support"))]
pub fn record_granted(
    tx: &shoal_store::Write<'_>,
    lease: &ResourceLease,
    definition: &Definition,
) -> anyhow::Result<()> {
    records::save_definition(tx, &lease.scope, &lease.pool, definition);
    records::put_lease(tx, lease)
}

/// Forget `lease` without its release's hook and approvals, as the
/// daemon's tests end one; whether it was held.
#[cfg(any(test, feature = "test-support"))]
pub fn forget_granted(tx: &shoal_store::Write<'_>, lease: &ResourceLease) -> bool {
    records::remove_lease(tx, &lease.workspace_id, &lease.pool, &lease.name)
}

#[cfg(test)]
mod tests;
