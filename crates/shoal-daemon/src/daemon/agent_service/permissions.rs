//! The permissions a caller gives the agents it starts.
use crate::config::modes::ModeName;
use crate::daemon::Manager;
use crate::daemon::scope::Caller;
use crate::model::Space;
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_agents::daemon::Permissions;
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::config::permissions::PermissionChange;
use shoal_protocol::config::permissions::PermissionsConfig;
use shoal_protocol::space_names::SpaceSelector;

impl Permissions for Manager {
    fn ensure_change_held<'a>(
        &'a self,
        giver: Option<&'a Caller>,
        space: &'a Space,
        change: &'a PermissionChange,
        repository: Option<&'a RepositoryId>,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(
            self.coordination
                .ensure_change_held(self, giver, space, change, repository),
        )
    }

    fn ensure_agent_held<'a>(
        &'a self,
        giver: Option<&'a Caller>,
        space: &'a SpaceSelector,
        mode: &'a ModeName,
        given: &'a PermissionsConfig,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(
            self.coordination
                .ensure_agent_held(self, giver, space, mode, given),
        )
    }
}
