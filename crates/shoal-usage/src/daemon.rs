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

pub trait Daemon: Send + Sync {
    fn spaces(&self) -> &dyn Spaces;
    fn settings(&self) -> &dyn Settings;
    fn repositories(&self) -> &dyn Repositories;
    fn machines(&self) -> &dyn Machines;
}

#[interface]
pub trait Spaces: Send + Sync {
    fn present_spaces(&self) -> BoxFuture<'_, Result<Vec<SpaceId>>>;

    fn find_space<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Option<Space>>>;

    fn space_sessions<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<SpaceSessions>>;
}

#[interface]
pub trait Settings: Send + Sync {
    fn integration<'a>(
        &'a self,
        space: &'a Space,
        agent: &'a Agent,
    ) -> BoxFuture<'a, Result<IntegrationKind>>;
}

#[interface]
pub trait Repositories: Send + Sync {
    fn repository<'a>(&'a self, id: &'a RepositoryId) -> BoxFuture<'a, Result<Repository>>;
}

#[interface]
pub trait Machines: Send + Sync {
    fn this_machine(&self) -> BoxFuture<'_, Result<Option<Machine>>>;
}
