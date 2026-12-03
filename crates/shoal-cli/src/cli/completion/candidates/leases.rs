//! The names of a workspace's leases and of what it may lease: resource
//! pools and their members, ports and simulators.
use anyhow::Result;
use clap_complete::engine::CompletionCandidate;

use super::super::{decorate::Target, typed::Typed};
use crate::client::{connection::CommandPaths, leases};
use shoal_ids::space_ids::SpaceId;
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
