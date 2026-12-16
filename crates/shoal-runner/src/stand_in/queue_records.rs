//! The agent queue's rows, of which the fixture records the admitted jobs,
//! the jobs a poll queued and the repositories whose job entries left, and
//! the jobs' spaces, which it numbers nowhere.
use std::collections::HashSet;

use anyhow::Result;
use shoal_daemon_base::Absent;
use shoal_ids::space_ids::SpaceNumber;
use shoal_ids::{queue_entry_ids::QueueEntryId, repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::{model::QueuedJob, space_names::SpaceName};
use shoal_store::{State, Write};

use super::Recorded;
use crate::daemon::{QueueRecords, SpaceRecords, UnlistedJobs, WaitingEntry};

impl QueueRecords for Recorded {
    fn forget_job_entries(&self, _: &Write<'_>, repository: &RepositoryId) -> Result<Vec<SpaceId>> {
        self.forgotten.lock().unwrap().push(repository.clone());
        Ok(Vec::new())
    }

    fn waiting_jobs(&self, state: &State) -> Vec<(QueueEntryId, RepositoryId, QueuedJob)> {
        Absent.waiting_jobs(state)
    }

    // The jobs a poll queued keep no entry here, so a later poll finds
    // none waiting, admitted or to forget.
    fn waiting_job_entries(&self, _: &State, _: &RepositoryId) -> Vec<WaitingEntry> {
        Vec::new()
    }

    fn admitted_jobs(&self, _: &State) -> Vec<(QueueEntryId, RepositoryId, QueuedJob)> {
        self.admitted.lock().unwrap().clone()
    }

    fn admitted_job_entries(&self, _: &State, _: &RepositoryId) -> Vec<WaitingEntry> {
        Vec::new()
    }

    fn remove_queue_entry(&self, db: &Write<'_>, id: &QueueEntryId) -> Result<()> {
        Absent.remove_queue_entry(db, id)
    }

    fn return_job_entry(&self, db: &Write<'_>, id: &QueueEntryId) -> Result<()> {
        Absent.return_job_entry(db, id)
    }

    fn delete_waiting_entry(&self, db: &Write<'_>, id: &QueueEntryId) -> Result<bool> {
        Absent.delete_waiting_entry(db, id)
    }

    fn forget_unlisted_job_entries(
        &self,
        _: &Write<'_>,
        _: &RepositoryId,
        _: &HashSet<String>,
    ) -> Result<UnlistedJobs> {
        Ok(UnlistedJobs::default())
    }

    fn queue_job(
        &self,
        _: &Write<'_>,
        _: &RepositoryId,
        job: &QueuedJob,
        _: &SpaceId,
    ) -> Result<()> {
        self.queued_jobs
            .lock()
            .unwrap()
            .push(job.job.handle.clone());
        Ok(())
    }

    fn job_space(&self, state: &State, id: &QueueEntryId) -> Option<SpaceId> {
        Absent.job_space(state, id)
    }

    fn job_entry_of_space(
        &self,
        state: &State,
        space: &SpaceId,
    ) -> Option<shoal_daemon_base::jobs::SpaceJob> {
        Absent.job_entry_of_space(state, space)
    }
}

impl SpaceRecords for Recorded {
    fn record_job_space(&self, _: &Write<'_>, _: &RepositoryId, _: &SpaceName) -> Result<SpaceId> {
        Ok(SpaceId::generate())
    }

    fn record_pooled_job_space(
        &self,
        _: &Write<'_>,
        _: &RepositoryId,
        _: (&SpaceId, &SpaceName, SpaceNumber),
    ) -> Result<()> {
        Ok(())
    }

    fn remove_job_space(&self, _: &Write<'_>, _: &SpaceId) -> Result<()> {
        Ok(())
    }

    fn show_job_space(&self, _: &Write<'_>, _: &SpaceId) -> Result<()> {
        Ok(())
    }

    fn hide_job_space(&self, _: &Write<'_>, _: &SpaceId) -> Result<()> {
        Ok(())
    }
}
