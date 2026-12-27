//! The agent queue's rows, and the executions, that the runner reads or
//! changes in its own transactions.
use shoal_store::{State, Write};
use std::collections::HashSet;

use anyhow::Result;
use std::sync::Arc;

use shoal_ids::{
    queue_entry_ids::QueueEntryId,
    repository_ids::RepositoryId,
    space_ids::{SpaceId, SpaceNumber},
};
use shoal_protocol::{space_names::SpaceName, time::UnixTime};
use shoal_runner::daemon::{
    ExecutionRecords, QueueRecords, RecordedExecutions, SpaceRecords, UnlistedJobs, WaitingEntry,
};

use crate::daemon::agent_queue::jobs::{self, JobEntry};
use crate::daemon::agent_service::AgentRecords;
use crate::{model::QueuedJob, state::QueueState};

/// The agent queue's rows, executions and spaces the runner changes in its
/// own transactions, with the records the spaces' own writers need.
pub(crate) struct RunnerRecords(pub(crate) Arc<dyn shoal_spaces::daemon::Records>);

impl shoal_runner::daemon::Records for RunnerRecords {
    fn queue(&self) -> &dyn QueueRecords {
        self
    }

    fn executions(&self) -> &dyn ExecutionRecords {
        self
    }

    fn spaces(&self) -> &dyn SpaceRecords {
        self
    }
}

impl SpaceRecords for RunnerRecords {
    fn record_job_space(
        &self,
        db: &Write<'_>,
        repository: &RepositoryId,
        name: &SpaceName,
    ) -> Result<SpaceId> {
        shoal_spaces::tasks::record_job_space(db, &*self.0, repository, name)
    }

    fn record_pooled_job_space(
        &self,
        db: &Write<'_>,
        repository: &RepositoryId,
        space: (&SpaceId, &SpaceName, SpaceNumber),
    ) -> Result<()> {
        shoal_spaces::tasks::record_pooled_job_space(db, &*self.0, repository, space)
    }

    fn remove_job_space(&self, db: &Write<'_>, id: &SpaceId) -> Result<()> {
        shoal_spaces::tasks::remove_job_space(db, id)
    }

    fn show_job_space(&self, db: &Write<'_>, id: &SpaceId) -> Result<()> {
        shoal_spaces::tasks::show_running_job(db, id)
    }

    fn hide_job_space(&self, db: &Write<'_>, id: &SpaceId) -> Result<()> {
        shoal_spaces::tasks::hide_waiting_job(db, &*self.0, id)
    }
}

impl QueueRecords for RunnerRecords {
    fn forget_job_entries(
        &self,
        db: &Write<'_>,
        repository: &RepositoryId,
    ) -> Result<Vec<SpaceId>> {
        Ok(jobs::forget_all(db, repository))
    }

    fn waiting_jobs(&self, state: &State) -> Vec<(QueueEntryId, RepositoryId, QueuedJob)> {
        jobs_in(state, QueueState::Queued)
    }

    fn waiting_job_entries(&self, state: &State, repository: &RepositoryId) -> Vec<WaitingEntry> {
        entries_in(state, QueueState::Queued, repository)
    }

    fn admitted_job_entries(&self, state: &State, repository: &RepositoryId) -> Vec<WaitingEntry> {
        entries_in(state, QueueState::Starting, repository)
    }

    fn admitted_jobs(&self, state: &State) -> Vec<(QueueEntryId, RepositoryId, QueuedJob)> {
        jobs_in(state, QueueState::Starting)
    }

    fn remove_queue_entry(&self, db: &Write<'_>, id: &QueueEntryId) -> Result<()> {
        jobs::remove(db, id);
        Ok(())
    }

    fn return_job_entry(&self, db: &Write<'_>, id: &QueueEntryId) -> Result<()> {
        crate::daemon::agent_queue::store::return_start(db, id);
        Ok(())
    }

    fn delete_waiting_entry(&self, db: &Write<'_>, id: &QueueEntryId) -> Result<bool> {
        crate::daemon::agent_queue::actions::delete_waiting(db, &AgentRecords, id)
    }

    fn forget_unlisted_job_entries(
        &self,
        db: &Write<'_>,
        repository: &RepositoryId,
        listed: &HashSet<String>,
    ) -> Result<UnlistedJobs> {
        let unlisted = jobs::forget_unlisted(db, repository, listed);
        Ok(UnlistedJobs {
            kept: unlisted.kept,
            forgotten: unlisted.forgotten,
        })
    }

    fn queue_job(
        &self,
        db: &Write<'_>,
        repository: &RepositoryId,
        (job, at): (&QueuedJob, UnixTime),
        space: &SpaceId,
    ) -> Result<()> {
        jobs::queue(db, repository, (job, at), space);
        Ok(())
    }

    fn job_space(&self, state: &State, id: &QueueEntryId) -> Option<SpaceId> {
        jobs::space_of(state, id)
    }

    fn job_entry_of_space(
        &self,
        state: &State,
        space: &SpaceId,
    ) -> Option<shoal_daemon_base::jobs::SpaceJob> {
        jobs::entry_of_space(state, space)
    }
}

impl ExecutionRecords for RunnerRecords {
    fn recorded_executions(&self, state: &State) -> RecordedExecutions {
        let mut recorded = RecordedExecutions::default();
        for (id, space) in shoal_store::execution_spaces(state) {
            recorded.ids.insert(id);
            recorded.spaces.insert(space);
        }
        recorded
    }
}

/// `repository`'s job entries in `state`, as the runner reads them.
fn entries_in(records: &State, state: QueueState, repository: &RepositoryId) -> Vec<WaitingEntry> {
    let entries = jobs::in_state(records, state, Some(repository));
    (entries.into_iter())
        .map(|entry| WaitingEntry {
            id: entry.id,
            name: entry.name,
            job: entry.job,
            space: entry.space,
        })
        .collect()
}

/// Every repository's job entries in `state`, as the runner reads them.
fn jobs_in(records: &State, state: QueueState) -> Vec<(QueueEntryId, RepositoryId, QueuedJob)> {
    let entries = jobs::in_state(records, state, None);
    (entries.into_iter())
        .map(
            |JobEntry {
                 id,
                 repository,
                 job,
                 ..
             }| (id, repository, job),
        )
        .collect()
}
