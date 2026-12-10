//! What usage needs of the rest of the daemon, one interface per capability
//! of the subsystem that provides it.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_interface_derive::interface;
use shoal_protocol::{
    agent::Agent,
    hub::Machine,
    integrations::IntegrationKind,
    model::{Repository, Space},
    transcripts::SpaceSessions,
};

/// The rest of the daemon, which the reading of sessions takes, as one
/// interface per capability.
pub trait Daemon: Send + Sync {
    fn spaces(&self) -> &dyn Spaces;
    fn settings(&self) -> &dyn Settings;
    fn repositories(&self) -> &dyn Repositories;
    fn machines(&self) -> &dyn Machines;
}

/// The spaces whose agents' sessions usage reads.
#[interface]
pub trait Spaces: Send + Sync {
    /// The spaces this machine has, removed ones aside.
    fn present_spaces(&self) -> BoxFuture<'_, Result<Vec<SpaceId>>>;

    /// The space `id`; none once it is gone.
    fn find_space<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Option<Space>>>;

    /// The sessions the agents of the space `id` reported, with each
    /// agent's integration and the environments its agents ran in.
    fn space_sessions<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<SpaceSessions>>;
}

/// The settings of spaces, as their config layers resolve them.
#[interface]
pub trait Settings: Send + Sync {
    /// The integration of `agent` in `space`.
    fn integration<'a>(
        &'a self,
        space: &'a Space,
        agent: &'a Agent,
    ) -> BoxFuture<'a, Result<IntegrationKind>>;
}

/// The registered repositories, whose origin a record copies in.
#[interface]
pub trait Repositories: Send + Sync {
    fn repository<'a>(&'a self, id: &'a RepositoryId) -> BoxFuture<'a, Result<Repository>>;
}

/// The hub's machines, which name the one a record was read on.
#[interface]
pub trait Machines: Send + Sync {
    /// This machine as the hub names it; none on a machine in no hub.
    fn this_machine(&self) -> BoxFuture<'_, Result<Option<Machine>>>;
}
