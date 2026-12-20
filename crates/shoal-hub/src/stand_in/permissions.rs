use anyhow::{Result, anyhow};
use futures_util::future::BoxFuture;
use shoal_daemon_base::{Absent, callers::Caller};
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::{config::permissions::Permissions, hub::routing::ChainedMode, model::Space};

use crate::daemon::SpacePermissions;

/// A machine whose spaces' permissions cannot be read, which their
/// summaries leave out.
pub(super) struct Unknown;

impl SpacePermissions for Unknown {
    fn caller_permissions<'a>(
        &'a self,
        caller: &'a Caller,
        repository: Option<&'a RepositoryId>,
    ) -> BoxFuture<'a, Result<Permissions>> {
        Absent.caller_permissions(caller, repository)
    }

    fn chained_permissions<'a>(
        &'a self,
        chain: &'a [ChainedMode],
        repository: &'a RepositoryId,
    ) -> BoxFuture<'a, Result<Permissions>> {
        Absent.chained_permissions(chain, repository)
    }

    fn chat_modes<'a>(&'a self, _: &'a Space) -> BoxFuture<'a, Result<Vec<ChainedMode>>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn space_permissions<'a>(
        &'a self,
        _: &'a SpaceId,
        _: Option<&'a RepositoryId>,
    ) -> BoxFuture<'a, Result<Permissions>> {
        Box::pin(async { Err(anyhow!("the stand-in daemon keeps no permissions")) })
    }
}
