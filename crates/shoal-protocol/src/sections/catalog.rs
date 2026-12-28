use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_selectors::LeaseKind;

use crate::config::repo::{ConflictPolicy, PortDefinition};
use crate::containers::ContainerCatalog;
use crate::model::PortCatalog;
use crate::resources::{CatalogPool, Overview, PoolStatus, ResourceKind};
use crate::secrets::CatalogSecret;
use crate::sim::SimulatorCatalog;

/// What a space may lease by its configuration, with how much of each pool
/// is in use: every kind, or the kind `only` alone.
#[derive(Debug, Default, Serialize, Deserialize, JsonSchema)]
pub struct Catalog {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub only: Option<LeaseKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ports: Option<PortChoices>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub simulators: Option<SimulatorCatalog>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub containers: Option<ContainerCatalog>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resources: Option<Vec<OfferedPool>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repos: Option<Vec<OfferedPool>>,
    /// Never their values or sources.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secrets: Option<Vec<CatalogSecret>>,
}

/// The range that automatic ports come from, and the configured ports.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct PortChoices {
    pub start: u16,
    pub end: u16,
    pub on_conflict: ConflictPolicy,
    pub configured: BTreeMap<String, PortDefinition>,
}

/// A pool of locks or of related repositories, as configured and as used
/// now.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct OfferedPool {
    #[serde(flatten)]
    pub pool: CatalogPool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<PoolStatus>,
}

/// The part of a catalog that `catalog/<kind>` or `catalog/<kind>/<name>`
/// names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CatalogPart<'a> {
    pub kind: LeaseKind,
    pub name: Option<&'a str>,
}

impl<'a> CatalogPart<'a> {
    /// The part `entry` spells, else the entries a catalog holds.
    pub fn parse(entry: &'a str) -> Result<Self, Vec<String>> {
        let (kind, name) = match entry.split_once('/') {
            Some((kind, name)) => (kind, Some(name)),
            None => (entry, None),
        };
        let named = (LeaseKind::ALL.into_iter()).find(|each| each.section().word() == kind);
        match named {
            Some(kind) => Ok(Self { kind, name }),
            None => Err(Self::names()),
        }
    }

    /// The kinds a path names a part by.
    pub fn names() -> Vec<String> {
        LeaseKind::ALL.iter().map(ToString::to_string).collect()
    }
}

impl Catalog {
    /// It with only what `part` names, else the entries of its kind.
    pub fn part(self, part: CatalogPart<'_>) -> Result<Self, Vec<String>> {
        let whole = Self {
            only: Some(part.kind),
            ..Self::default()
        };
        let mut held = match part.kind {
            LeaseKind::Ports => Self {
                ports: self.ports,
                ..whole
            },
            LeaseKind::Sims => Self {
                simulators: self.simulators,
                ..whole
            },
            LeaseKind::Containers => Self {
                containers: self.containers,
                ..whole
            },
            LeaseKind::Resources => Self {
                resources: self.resources,
                ..whole
            },
            LeaseKind::Repos => Self {
                repos: self.repos,
                ..whole
            },
            LeaseKind::Secrets => Self {
                secrets: self.secrets,
                ..whole
            },
        };
        let Some(name) = part.name else {
            return Ok(held);
        };
        let names = held.names();
        if !names.iter().any(|each| each == name) {
            let within = |name: &String| format!("{}/{name}", part.kind);
            return Err(names.iter().map(within).collect());
        }
        held.retain(name);
        Ok(held)
    }

    /// The names of the entries it configures, of every kind.
    pub fn names(&self) -> Vec<String> {
        let ports = (self.ports.iter()).flat_map(|ports| ports.configured.keys());
        let profiles = (self.simulators.iter()).flat_map(|sims| sims.policy.profiles.keys());
        let pools = (self.resources.iter().chain(&self.repos))
            .flatten()
            .map(|offered| &offered.pool.name);
        let secrets = self.secrets.iter().flatten().map(|secret| &secret.name);
        (ports.chain(profiles).chain(pools).chain(secrets))
            .cloned()
            .collect()
    }

    fn retain(&mut self, name: &str) {
        if let Some(ports) = &mut self.ports {
            ports.configured.retain(|each, _| each == name);
        }
        if let Some(sims) = &mut self.simulators {
            sims.policy.profiles.retain(|each, _| each == name);
        }
        for pools in [&mut self.resources, &mut self.repos].into_iter().flatten() {
            pools.retain(|offered| offered.pool.name == name);
        }
        if let Some(secrets) = &mut self.secrets {
            secrets.retain(|secret| secret.name == name);
        }
    }

    /// The pools of locks among `configured`, then those of repositories,
    /// each with what `now` says of its use. A pool of both is in both, with
    /// the members of each.
    pub fn pools(
        configured: crate::resources::Catalog,
        now: &Overview,
    ) -> (Vec<OfferedPool>, Vec<OfferedPool>) {
        let offered = |kept: fn(ResourceKind) -> bool| {
            (configured.pools.iter())
                .filter_map(|pool| OfferedPool::of(pool, now, kept))
                .collect()
        };
        (
            offered(|kind| kind != ResourceKind::Repo),
            offered(|kind| kind == ResourceKind::Repo),
        )
    }
}

impl OfferedPool {
    /// `pool` with the members `kept` keeps; none where it keeps none.
    fn of(pool: &CatalogPool, now: &Overview, kept: fn(ResourceKind) -> bool) -> Option<Self> {
        let mut pool = pool.clone();
        (pool.definition.resources).retain(|_, resource| kept(resource.kind));
        if pool.definition.resources.is_empty() {
            return None;
        }
        let usage = (now.pools.iter())
            .find(|used| used.name == pool.name && used.scope == pool.scope)
            .cloned()
            .map(|mut used| {
                used.resources.retain(|resource| kept(resource.kind));
                used
            });
        Some(Self { pool, usage })
    }
}

impl From<PortCatalog> for PortChoices {
    fn from(catalog: PortCatalog) -> Self {
        Self {
            start: catalog.start,
            end: catalog.end,
            on_conflict: catalog.on_conflict,
            configured: catalog.configured,
        }
    }
}

#[cfg(test)]
mod tests;
