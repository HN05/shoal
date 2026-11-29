//! The permissions of the user, which hold whatever an agent is given.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::callers::Caller;
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::config::{
    modes::ModeName,
    permissions::{PermissionChange, PermissionsConfig},
};
use shoal_protocol::model::Space;
use shoal_protocol::space_names::SpaceSelector;

use super::Recorded;
use crate::daemon::Permissions;

impl Permissions for Recorded {
    fn ensure_change_held<'a>(
        &'a self,
        _: Option<&'a Caller>,
        _: &'a Space,
        _: &'a PermissionChange,
        _: Option<&'a RepositoryId>,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }

    fn ensure_agent_held<'a>(
        &'a self,
        _: Option<&'a Caller>,
        _: &'a SpaceSelector,
        _: &'a ModeName,
        _: &'a PermissionsConfig,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }
}
