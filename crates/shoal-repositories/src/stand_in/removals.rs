//! Removals during which no conversion hands a space over.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::Absent;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::model::{RepositoryRemoval, Workspace};

use crate::daemon::Removals;

/// No converted space waits for its handover.
pub(super) struct NoHandovers;

impl Removals for NoHandovers {
    fn ensure_removable_workspace<'a>(
        &'a self,
        workspace: &'a Workspace,
    ) -> BoxFuture<'a, Result<()>> {
        Absent.ensure_removable_workspace(workspace)
    }

    fn remove_for_repository<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<()>> {
        Absent.remove_for_repository(id)
    }

    fn hold_handovers<'a>(
        &'a self,
        work: BoxFuture<'a, Result<Option<RepositoryRemoval>>>,
    ) -> BoxFuture<'a, Result<Option<RepositoryRemoval>>> {
        work
    }
}
