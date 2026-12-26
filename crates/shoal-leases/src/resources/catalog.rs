use anyhow::{Context as _, Result, ensure};
use std::collections::BTreeMap;

use super::{
    records::{leases, stored_definition},
    usage::{PoolUsage, ResourceConfigExt, grouped_usage},
};
use crate::{Leases, daemon::Daemon, holders::Holder};
use shoal_ids::space_ids::SpaceId;
pub use shoal_protocol::resources::{
    Catalog, CatalogPool, Definition, LockMode, Overview, PoolStatus, ResourceLease,
    ResourceStatus, Scope, definitions,
};
use shoal_protocol::space_names::SpaceSelector;

impl Leases {
    pub(super) async fn resource_definitions(
        &self,
        daemon: &dyn Daemon,
        holder: &Holder,
    ) -> Result<BTreeMap<String, (Scope, Definition)>> {
        let config = self.config.current();
        let repo = holder.settings(daemon, &config).await?;
        let global = config.global_settings()?;
        let global = definitions(&global.resources, &global.resource_pools)?;
        let local = definitions(&repo.resources, &repo.resource_pools)?;
        let mut result: BTreeMap<_, _> = global
            .into_iter()
            .map(|(name, definition)| (name, (Scope::Global, definition)))
            .collect();
        for (name, definition) in local {
            if let Some((_, machine)) = result.get(&name) {
                ensure!(
                    machine == &definition,
                    "repo definition for {name} conflicts with the global resource; rename it or use the global definition"
                );
            } else {
                let repository = (holder.repository_id())
                    .context("a space without a repository holds no repository's lease")?;
                result.insert(name, (Scope::Repo(repository.clone()), definition));
            }
        }
        Ok(result)
    }

    pub async fn list_resources(
        &self,
        daemon: &dyn Daemon,
        selector: Option<&SpaceSelector>,
    ) -> Result<Vec<ResourceLease>> {
        let owner = self.workspace_filter(daemon, selector).await?;
        Ok(self.resources_held_by(owner.as_ref()))
    }

    pub fn resources_held_by(&self, owner: Option<&SpaceId>) -> Vec<ResourceLease> {
        leases(&self.store.state(), owner)
    }

    pub(crate) fn permit_leases(&self) -> Vec<ResourceLease> {
        leases(&self.store.state(), None)
    }

    pub async fn resource_catalog(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
    ) -> Result<Catalog> {
        let holder = Holder::Workspace(daemon.spaces().workspace(selector).await?);
        let pools = self
            .resource_definitions(daemon, &holder)
            .await?
            .into_iter()
            .map(|(name, (scope, definition))| CatalogPool {
                name,
                scope,
                definition,
            })
            .collect();
        Ok(Catalog { pools })
    }

    pub async fn resource_overview(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
    ) -> Result<Overview> {
        let holder = Holder::Workspace(daemon.spaces().workspace(selector).await?);
        let definitions = self.resource_definitions(daemon, &holder).await?;
        let state = self.store.state();
        let all = leases(&state, None);
        let mut grouped = grouped_usage(&all);
        let mut pools = Vec::new();
        for (name, (scope, definition)) in &definitions {
            let usage = grouped.remove(&(scope, name.as_str())).unwrap_or_default();
            let matches = usage.slots == 0
                || stored_definition(&state, scope, name).as_ref() == Some(definition);
            pools.push(pool_status(
                name.clone(),
                scope.clone(),
                definition,
                &usage,
                matches,
            ));
        }
        Ok(Overview {
            pools,
            leases: all
                .into_iter()
                .filter(|l| &l.workspace_id == holder.id())
                .collect(),
        })
    }
}

pub(super) fn pool_status(
    name: String,
    scope: Scope,
    definition: &Definition,
    usage: &PoolUsage<'_>,
    matches: bool,
) -> PoolStatus {
    let used = usage.slots;
    let pool_available = if matches {
        definition.capacity.saturating_sub(used)
    } else {
        0
    };
    let resources: Vec<_> = definition
        .resources
        .iter()
        .map(|(name, r)| {
            let occupancy = usage.member(name);
            let used = occupancy.slots();
            ResourceStatus {
                kind: r.kind,
                readers: occupancy.readers,
                writers: occupancy.writers,
                read_available: matches && r.can_acquire(LockMode::Read, occupancy, pool_available),
                write_available: matches
                    && r.can_acquire(LockMode::Write, occupancy, pool_available),
                name: name.clone(),
                capacity: r.capacity,
                used,
                available: r.capacity.saturating_sub(used).min(pool_available),
            }
        })
        .collect();
    let available = pool_available.min(resources.iter().map(|r| r.available).sum());
    PoolStatus {
        name,
        scope,
        capacity: definition.capacity,
        used,
        available,
        configuration_matches: matches,
        resources,
    }
}
