use anyhow::{Context as _, Result, bail};
use shoal_protocol::protocol::{
    ContainerMethod, PortMethod, ResourceMethod, SecretMethod, SimulatorMethod,
};
use shoal_protocol::sections::{Catalog, CatalogPart, Content, OfferedPool};
use shoal_protocol::space_names::SpaceSelector;
use shoal_selectors::LeaseKind;

use super::super::super::{Manager, scope::Caller};
use super::{SectionPage, confined};
use crate::protocol::Operation;

/// How many requests a history shows unless asked for more.
const REQUESTS: u32 = 20;

/// The reads of what a space may lease, each confined as the request for
/// that kind alone is.
pub(super) struct CatalogReads<'a> {
    manager: &'a Manager,
    caller: &'a Caller,
    space: &'a SpaceSelector,
}

impl<'a> CatalogReads<'a> {
    pub(super) fn new(manager: &'a Manager, caller: &'a Caller, space: &'a SpaceSelector) -> Self {
        Self {
            manager,
            caller,
            space,
        }
    }

    /// The kind `entry` names a part of, or every kind for none or for an
    /// entry no catalog holds, whose refusal lists what it holds.
    pub(super) async fn read(&self, entry: Option<&str>) -> Result<Catalog> {
        let part = entry.and_then(|entry| CatalogPart::parse(entry).ok());
        let mut catalog = Catalog::default();
        for kind in LeaseKind::ALL {
            if part.is_none_or(|part| part.kind == kind) {
                self.add(kind, &mut catalog).await?;
            }
        }
        Ok(catalog)
    }

    async fn add(&self, kind: LeaseKind, catalog: &mut Catalog) -> Result<()> {
        let (manager, leases, space) = (self.manager, &self.manager.leases, self.space);
        let workspace = space.clone();
        match kind {
            LeaseKind::Ports => {
                self.confine(PortMethod::PortCatalog { workspace }).await?;
                catalog.ports = Some(leases.port_catalog(manager, space).await?.into());
            }
            LeaseKind::Sims => {
                self.confine(SimulatorMethod::SimCatalog { workspace })
                    .await?;
                catalog.simulators = Some(leases.simulator_catalog(manager, space).await?);
            }
            LeaseKind::Containers => {
                self.confine(ContainerMethod::ContainerCatalog { workspace })
                    .await?;
                catalog.containers = Some(leases.container_catalog(manager, space).await?);
            }
            LeaseKind::Resources => catalog.resources = Some(self.pools().await?.0),
            LeaseKind::Repos => catalog.repos = Some(self.pools().await?.1),
            LeaseKind::Secrets => {
                self.confine(SecretMethod::SecretCatalog { workspace })
                    .await?;
                catalog.secrets = Some(leases.secret_catalog(manager, space).await?.secrets);
            }
        }
        Ok(())
    }

    async fn pools(&self) -> Result<Pools> {
        let workspace = self.space.clone();
        self.confine(ResourceMethod::ResourceCatalog { workspace })
            .await?;
        let leases = &self.manager.leases;
        let configured = leases.resource_catalog(self.manager, self.space).await?;
        let used = leases.resource_overview(self.manager, self.space).await?;
        Ok(Catalog::pools(configured, &used))
    }

    async fn confine(&self, method: impl Into<Operation>) -> Result<()> {
        confined(self.manager, self.caller, method).await?;
        Ok(())
    }
}

/// Those of locks, then those of related repositories.
type Pools = (Vec<OfferedPool>, Vec<OfferedPool>);

/// The requests for clean simulators of `space`, or of every space the
/// caller may list them of.
pub(super) async fn history(
    manager: &Manager,
    caller: &Caller,
    space: Option<&SpaceSelector>,
    page: &SectionPage,
) -> Result<Content> {
    let before = (page.after.as_deref())
        .map(|after| after.trim_start_matches('#').parse())
        .transpose()
        .context("a page of history starts after a request's number, such as 42")?;
    let method = SimulatorMethod::SimHistory {
        workspace: space.cloned(),
        limit: page.limit.unwrap_or(REQUESTS),
        before,
    };
    let Operation::Simulator(SimulatorMethod::SimHistory {
        workspace,
        limit,
        before,
    }) = confined(manager, caller, method).await?
    else {
        bail!("the history's read changed its kind");
    };
    let requests = (manager.leases)
        .clean_history(manager, workspace.as_ref(), limit, before)
        .await?;
    Ok(Content::History { requests })
}
