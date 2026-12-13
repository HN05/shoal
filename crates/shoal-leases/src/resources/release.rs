use anyhow::{Context, Result, ensure};
use shoal_daemon_base::claims::ClaimMode;
use shoal_ids::space_ids::SpaceId;
use shoal_store::{Read, Write};

use super::records::{named_lease, put_lease, remove_lease};
use crate::{
    Leases,
    daemon::{Daemon, Records},
    hooks::{Hook, HookKind},
    model::Workspace,
    store,
};
use shoal_protocol::acquirers::Acquirer;
use shoal_protocol::approvals::Target;
pub use shoal_protocol::resources::{ResourceLease, Scope};
use shoal_protocol::space_names::SpaceSelector;

impl Leases {
    pub async fn release_resource(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        pool: String,
        name: String,
    ) -> Result<()> {
        self.release_resource_held_by(daemon, selector, pool, name, None)
            .await
            .map(drop)
    }

    /// Releases nothing when `holder` names an acquirer the lease no longer
    /// has, as when the user took over an agent's lease since a release of it
    /// was decided. Only a release without `holder`, which someone asked
    /// for, counts as activity.
    pub async fn release_resource_held_by(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        pool: String,
        name: String,
        holder: Option<&Acquirer>,
    ) -> Result<bool> {
        let workspace = daemon.spaces().workspace(selector).await?;
        if holder.is_none() {
            daemon.spaces().touch(&workspace.id).await;
        }
        let hook = daemon
            .hooks()
            .hook(&workspace, HookKind::PreResourceRelease)
            .await?;
        let mode = if hook.is_some() {
            ClaimMode::Exclusive
        } else {
            ClaimMode::Shared
        };
        let _resources = self.claims.space_resources([&workspace.id], mode).await?;
        let (id, lookup_pool, lookup_name) = (workspace.id.clone(), pool.clone(), name.clone());
        let owned = self
            .store
            .read(move |db| releasable_lease(db, &id, &lookup_pool, &lookup_name))
            .await?;
        if let Some(holder) = holder
            && owned.as_ref().is_none_or(|lease| lease.acquirer != *holder)
        {
            return Ok(false);
        }
        if let Some(lease) = &owned {
            self.run_resource_release_hook(daemon, &workspace, lease, hook.as_deref())
                .await?;
        }
        let holder = holder.cloned();
        let records = self.records.clone();
        self.store
            .write(move |tx| {
                release_lease(tx, &*records, &workspace, &pool, &name, holder.as_ref())
            })
            .await
    }

    pub async fn give_resource_lease_to_user(
        &self,
        workspace: &SpaceId,
        pool: &str,
        name: &str,
    ) -> Result<()> {
        let (workspace, pool, name) = (workspace.clone(), pool.to_owned(), name.to_owned());
        self.store
            .write(move |tx| {
                let Some(mut lease) = named_lease(&tx.state(), &workspace, &pool, &name) else {
                    return Ok(());
                };
                lease.acquirer = Acquirer::User;
                put_lease(tx, &lease)
            })
            .await
    }

    pub async fn run_resource_release_hook(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
        lease: &ResourceLease,
        command: Option<&std::path::Path>,
    ) -> Result<()> {
        if let Some(command) = command {
            daemon.hooks().verify_worktree(workspace).await?;
            (daemon
                .hooks()
                .run_hook(workspace, Hook::PreResourceRelease(lease), command))
            .await
            .context("resource lease retained; retry release after fixing its hook")?;
        }
        Ok(())
    }
}

pub(super) fn releasable_lease(
    db: &Read<'_>,
    workspace: &SpaceId,
    pool: &str,
    name: &str,
) -> Result<Option<ResourceLease>> {
    store::require_ready(db.state(), workspace)?;
    Ok(named_lease(db.state(), workspace, pool, name))
}

/// Works in either scope, so release works even after the pool definition is
/// edited or deleted.
pub(super) fn release_lease(
    tx: &Write<'_>,
    records: &dyn Records,
    workspace: &Workspace,
    pool: &str,
    name: &str,
    holder: Option<&Acquirer>,
) -> Result<bool> {
    store::require_ready(&tx.state(), &workspace.id)?;
    if let Some(holder) = holder {
        let current = named_lease(&tx.state(), &workspace.id, pool, name);
        if current.is_none_or(|lease| lease.acquirer != *holder) {
            return Ok(false);
        }
    }
    let mut released = false;
    for scope in [
        Scope::Global,
        Scope::Repo(workspace.repository_id().clone()),
    ] {
        let target = Target::Resource {
            scope,
            pool: pool.to_owned(),
        };
        released |= records
            .approvals()
            .release_approval(tx, &workspace.id, &target, name)?;
    }
    ensure!(
        remove_lease(tx, &workspace.id, pool, name) || released,
        "unknown resource lease or approval request"
    );
    Ok(true)
}
