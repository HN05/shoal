//! The leases spaces hold, for the tests that lease nothing.
use std::path::Path;

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::Absent;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::containers::ContainerProject;
use shoal_protocol::model::KeptLease;
use shoal_protocol::model::Workspace;
use shoal_protocol::resources::ResourceLease;
use shoal_protocol::sim::Simulator;
use shoal_protocol::space_names::SpaceSelector;

use crate::daemon::Leases;

/// Spaces that hold no lease, simulator or container.
pub(crate) struct Unheld;

impl Leases for Unheld {
    fn container_project<'a>(
        &'a self,
        _: &'a SpaceId,
    ) -> BoxFuture<'a, Result<Option<ContainerProject>>> {
        Box::pin(async { Ok(Default::default()) })
    }

    fn list_resources<'a>(
        &'a self,
        _: Option<&'a SpaceSelector>,
    ) -> BoxFuture<'a, Result<Vec<ResourceLease>>> {
        Box::pin(async { Ok(Default::default()) })
    }

    fn list_simulators<'a>(
        &'a self,
        _: Option<&'a SpaceId>,
    ) -> BoxFuture<'a, Result<Vec<Simulator>>> {
        Box::pin(async { Ok(Default::default()) })
    }

    fn remove_containers<'a>(&'a self, _: &'a Workspace) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }

    fn remove_simulators<'a>(&'a self, _: &'a SpaceId) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }

    fn kept_leases<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Vec<KeptLease>>> {
        Leases::kept_leases(&Absent, id)
    }

    fn run_resource_release_hook<'a>(
        &'a self,
        workspace: &'a Workspace,
        lease: &'a ResourceLease,
        command: Option<&'a Path>,
    ) -> BoxFuture<'a, Result<()>> {
        Leases::run_resource_release_hook(&Absent, workspace, lease, command)
    }
}

/// Spaces whose containers cannot be taken down, and that hold nothing
/// else.
pub(crate) struct StuckContainers;

impl Leases for StuckContainers {
    fn container_project<'a>(
        &'a self,
        id: &'a SpaceId,
    ) -> BoxFuture<'a, Result<Option<ContainerProject>>> {
        Unheld.container_project(id)
    }

    fn list_resources<'a>(
        &'a self,
        selector: Option<&'a SpaceSelector>,
    ) -> BoxFuture<'a, Result<Vec<ResourceLease>>> {
        Unheld.list_resources(selector)
    }

    fn list_simulators<'a>(
        &'a self,
        owner: Option<&'a SpaceId>,
    ) -> BoxFuture<'a, Result<Vec<Simulator>>> {
        Unheld.list_simulators(owner)
    }

    fn remove_containers<'a>(&'a self, _: &'a Workspace) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { anyhow::bail!("the containers did not stop") })
    }

    fn remove_simulators<'a>(&'a self, owner: &'a SpaceId) -> BoxFuture<'a, Result<()>> {
        Unheld.remove_simulators(owner)
    }

    fn kept_leases<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Vec<KeptLease>>> {
        Unheld.kept_leases(id)
    }

    fn run_resource_release_hook<'a>(
        &'a self,
        workspace: &'a Workspace,
        lease: &'a ResourceLease,
        command: Option<&'a Path>,
    ) -> BoxFuture<'a, Result<()>> {
        Unheld.run_resource_release_hook(workspace, lease, command)
    }
}
