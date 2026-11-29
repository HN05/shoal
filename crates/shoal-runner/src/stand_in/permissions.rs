//! The user as every caller.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::callers::Caller;
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::config::permissions::PermissionKey;

use crate::daemon::Permissions;

/// The user, whose every action goes ahead.
pub(super) struct User;

impl Permissions for User {
    fn authorize<'a>(
        &'a self,
        _: Option<&'a Caller>,
        _: PermissionKey,
        _: String,
        _: Option<RepositoryId>,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }
}
