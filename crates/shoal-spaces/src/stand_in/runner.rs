//! The runner's CI jobs, for the tests that run none.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::model::{QueueEntry, QueuedJob, Space, Workspace};

use crate::daemon::Runner;

/// A runner that runs no CI job.
pub(crate) struct Idle;

impl Runner for Idle {
    fn attach_jobs<'a>(&'a self, _: &'a mut [Space]) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }

    fn cancel_job_before_stopping<'a>(
        &'a self,
        _: &'a SpaceId,
        _: shoal_daemon_base::jobs::JobStop,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }

    fn linked_job_workspaces<'a>(
        &'a self,
        _: &'a SpaceId,
    ) -> BoxFuture<'a, Result<Vec<Workspace>>> {
        Box::pin(async { Ok(Default::default()) })
    }

    fn linked_waiting_jobs<'a>(&'a self, _: &'a SpaceId) -> BoxFuture<'a, Result<Vec<QueueEntry>>> {
        Box::pin(async { Ok(Default::default()) })
    }

    fn workspace_job<'a>(
        &'a self,
        _: &'a SpaceId,
    ) -> BoxFuture<'a, Result<Option<Box<QueuedJob>>>> {
        Box::pin(async { Ok(Default::default()) })
    }
}
