//! An agent queue that is never suspended, whose live entries and opened
//! launches a test records.
use std::collections::HashSet;
use std::sync::atomic::Ordering;

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::Absent;
use shoal_daemon_base::claims::Claim;
use shoal_daemon_base::jobs::AdmittedJob;
use shoal_forge_types::items::reference::ItemRef;
use shoal_ids::{queue_entry_ids::QueueEntryId, space_ids::SpaceId};
use shoal_protocol::{model::QueueEntry, runs::Tokens};

use super::Recorded;
use crate::daemon::Queue;

impl Queue for Recorded {
    fn queue_entries(&self) -> BoxFuture<'_, Result<Vec<QueueEntry>>> {
        Absent.queue_entries()
    }

    fn live_queue_entries(&self) -> BoxFuture<'_, Result<HashSet<QueueEntryId>>> {
        let queue = self.queue.lock().unwrap().clone();
        Box::pin(async move { Ok(queue) })
    }

    fn started_launch<'a>(
        &'a self,
        entry: &'a QueueEntryId,
    ) -> BoxFuture<'a, Result<Option<SpaceId>>> {
        let opened = self.opened.lock().unwrap().get(entry).cloned();
        Box::pin(async move { Ok(opened) })
    }

    fn queued_issues(&self) -> BoxFuture<'_, Result<HashSet<ItemRef>>> {
        let issues = self.queued_issues.lock().unwrap().clone();
        Box::pin(async move { Ok(issues) })
    }

    fn job_could_start(&self) -> BoxFuture<'_, Result<bool>> {
        let could = self.could_start.load(Ordering::Relaxed);
        Box::pin(async move { Ok(could) })
    }

    fn wake_admission(&self) {
        Absent.wake_admission()
    }

    fn queue_suspended(&self) -> bool {
        Absent.queue_suspended()
    }

    fn claim_admission(&self) -> BoxFuture<'_, Result<Claim>> {
        Absent.claim_admission()
    }

    fn job_tokens(&self, space: &SpaceId) -> Option<Tokens> {
        Absent.job_tokens(space)
    }

    fn take_admitted_job(&self, entry: &QueueEntryId) -> Option<AdmittedJob> {
        Absent.take_admitted_job(entry)
    }
}
