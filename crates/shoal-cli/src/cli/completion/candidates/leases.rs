//! The names of a workspace's leases and of what it may lease: resource
//! pools and their members, ports, simulators and holds.
use anyhow::Result;
use clap_complete::engine::CompletionCandidate;

use super::super::{decorate::Target, typed::Typed};
use crate::client::{connection::CommandPaths, leases};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::model::SpaceHold;
use shoal_protocol::sim::SimulatorCatalog;
use shoal_protocol::space_names::SpaceSelector;

impl Typed {
    /// The names `target` asks for of `workspace`'s leases.
    pub(super) async fn lease_names(
        &self,
        paths: &CommandPaths,
        workspace: &SpaceId,
        target: Target,
    ) -> Result<Vec<CompletionCandidate>> {
        let mut names = vec![];
        match target {
            Target::Pools | Target::Members | Target::ResourceNames => {
                let overview = leases::resources(SpaceSelector::id(workspace))
                    .send(paths)
                    .await?;
                match target {
                    Target::Pools => names.extend(overview.pools.into_iter().map(|p| p.name)),
                    Target::Members => names.extend(
                        overview
                            .pools
                            .into_iter()
                            .filter(|p| Some(&p.name) == self.pool.as_ref())
                            .flat_map(|p| p.resources.into_iter().map(|r| r.name)),
                    ),
                    _ => names.extend(
                        overview
                            .leases
                            .into_iter()
                            .filter(|l| Some(&l.pool) == self.pool.as_ref())
                            .map(|l| l.name),
                    ),
                }
            }
            Target::Ports | Target::ReservedPorts => {
                if matches!(target, Target::Ports) {
                    let catalog = leases::port_catalog(SpaceSelector::id(workspace))
                        .send(paths)
                        .await?;
                    names.extend(catalog.configured.into_keys());
                }
                let overview = leases::ports(SpaceSelector::id(workspace))
                    .send(paths)
                    .await?;
                names.extend(overview.reserved.into_iter().map(|p| p.name));
            }
            Target::SimNames => {
                let simulators =
                    leases::simulator_devices(paths, Some(SpaceSelector::id(workspace))).await?;
                names.extend(simulators.into_iter().filter_map(|s| s.lease_name));
            }
            _ => unreachable!("{target:?} names no lease"),
        }
        Ok(names.into_iter().map(CompletionCandidate::new).collect())
    }
}

/// The holds on `space`.
pub(super) async fn holds(
    paths: &CommandPaths,
    space: &SpaceId,
) -> Result<Vec<CompletionCandidate>> {
    let holds = leases::holds(SpaceSelector::id(space)).send(paths).await?;
    Ok(hold_candidates(&holds))
}

/// Each hold by its name, described by its reason when it gave one.
pub(in crate::cli::completion) fn hold_candidates(holds: &[SpaceHold]) -> Vec<CompletionCandidate> {
    (holds.iter())
        .map(|hold| {
            CompletionCandidate::new(hold.name.clone()).help(hold.reason.clone().map(Into::into))
        })
        .collect()
}

/// The installed simulator runtimes, or for `Target::SimulatorDevices`
/// device types, that `workspace` may lease.
pub(super) async fn simulator_inventory(
    paths: &CommandPaths,
    workspace: &SpaceId,
    target: Target,
) -> Result<Vec<CompletionCandidate>> {
    let catalog = leases::simulator_catalog(paths, SpaceSelector::id(workspace)).await?;
    Ok(match target {
        Target::SimulatorDevices => device_type_candidates(&catalog),
        _ => runtime_candidates(&catalog),
    })
}

/// Each available runtime by its identifier, which has no spaces for a
/// shell to quote, described by its name.
pub(in crate::cli::completion) fn runtime_candidates(
    catalog: &SimulatorCatalog,
) -> Vec<CompletionCandidate> {
    (catalog.runtimes.iter())
        .filter(|runtime| runtime.is_available)
        .map(|runtime| {
            CompletionCandidate::new(runtime.identifier.clone())
                .help(Some(runtime.name.clone().into()))
        })
        .collect()
}

/// Each device type by its identifier, described by its name.
pub(in crate::cli::completion) fn device_type_candidates(
    catalog: &SimulatorCatalog,
) -> Vec<CompletionCandidate> {
    (catalog.device_types.iter())
        .map(|device| {
            CompletionCandidate::new(device.identifier.clone())
                .help(Some(device.name.clone().into()))
        })
        .collect()
}
