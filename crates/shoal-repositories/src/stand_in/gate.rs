//! A gate agent with no runs.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_ids::repository_ids::RepositoryId;

use crate::daemon::Gate;

/// No gate run works in any repository.
pub(super) struct Idle;

impl Gate for Idle {
    fn ensure_no_gate_runs_in<'a>(&'a self, _: &'a RepositoryId) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }
}
