//! The agent queue's rows, of which the fixture records the admitted jobs
//! and the repositories whose job entries left.
use std::collections::HashSet;

use anyhow::Result;
use rusqlite::Connection;
use shoal_daemon_base::Absent;
use shoal_ids::{queue_entry_ids::QueueEntryId, repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::{model::QueuedJob, state::QueueState};
use shoal_store::Write;

use super::Recorded;
use crate::daemon::{QueueRecords, UnlistedJobs, WaitingEntry};

impl QueueRecords for Recorded {
    fn forget_job_entries(&self, _: &Write<'_>, repository: &RepositoryId) -> Result<Vec<SpaceId>> {
        self.forgotten.lock().unwrap().push(repository.clone());
        Ok(Vec::new())
    }

    fn waiting_jobs(
        &self,
        db: &Connection,
    ) -> Result<Vec<(QueueEntryId, RepositoryId, QueuedJob)>> {
        Absent.waiting_jobs(db)
    }

    fn waiting_job_entries(
        &self,
        db: &Connection,
        repository: &RepositoryId,
    ) -> Result<Vec<WaitingEntry>> {
        Absent.waiting_job_entries(db, repository)
    }

    fn admitted_jobs(
        &self,
        _: &Connection,
    ) -> Result<Vec<(QueueEntryId, RepositoryId, QueuedJob)>> {
        Ok(self.admitted.lock().unwrap().clone())
    }

    fn admitted_job_entries(
        &self,
        db: &Connection,
        repository: &RepositoryId,
    ) -> Result<Vec<WaitingEntry>> {
        Absent.admitted_job_entries(db, repository)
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
        db: &Write<'_>,
        repository: &RepositoryId,
        listed: &HashSet<String>,
    ) -> Result<UnlistedJobs> {
        Absent.forget_unlisted_job_entries(db, repository, listed)
    }

    fn queue_job(
        &self,
        db: &Write<'_>,
        repository: &RepositoryId,
        job: &QueuedJob,
        space: &SpaceId,
    ) -> Result<()> {
        Absent.queue_job(db, repository, job, space)
    }

    fn job_space(&self, db: &Connection, id: &QueueEntryId) -> Result<Option<SpaceId>> {
        Absent.job_space(db, id)
    }

    fn job_entry_of_space(
        &self,
        db: &Connection,
        space: &SpaceId,
    ) -> Result<Option<(QueueEntryId, QueueState)>> {
        Absent.job_entry_of_space(db, space)
    }
}
