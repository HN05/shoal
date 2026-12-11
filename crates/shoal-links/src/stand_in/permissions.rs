//! The user as every caller.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::{callers::Caller, permitted_actions::Action};
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::config::permissions::{PermissionKey, Permissions as Held, PermissionsConfig};

use super::StandIn;
use crate::daemon::Permissions;

/// Every caller acts as the user, whose every action goes ahead.
impl Permissions for StandIn {
    fn authorize_action<'a>(&'a self, _: &'a Caller, _: Action) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }

    fn authorize_actions<'a>(&'a self, _: &'a Caller, _: Vec<Action>) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }

    fn caller_permissions<'a>(
        &'a self,
        _: &'a Caller,
        _: Option<&'a RepositoryId>,
    ) -> BoxFuture<'a, Result<Held>> {
        Box::pin(async { Ok(Held::of_mode(PermissionsConfig::ROOT)) })
    }

    fn refuse_denied<'a>(
        &'a self,
        _: &'a Caller,
        _: PermissionKey,
        _: Option<&'a RepositoryId>,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }
}
