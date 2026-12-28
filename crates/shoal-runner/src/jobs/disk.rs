use super::{ClaimedJob, JobStop, claimed, lock};
use crate::{Runner, daemon::Daemon, log};
use futures_util::future::join_all;

use shoal_ids::queue_entry_ids::QueueEntryId;

pub(super) struct Pending {
    cause: JobStop,
    launched: Option<ClaimedJob>,
}

impl Runner {
    pub fn plan_disk_stops(&self, cause: JobStop) {
        let mut pending = lock(&self.jobs.disk_stops);
        let state = self.store.state();
        let executions = self.records.executions().recorded_executions(&state);
        for job in claimed::claims(&state) {
            let running = job.has_runner(&executions);
            if running || (job.execution_id.is_none() && super::claiming(&state, &job.id)) {
                let plan = pending.entry(job.id.clone()).or_insert_with(|| Pending {
                    cause: cause.clone(),
                    launched: None,
                });
                if running {
                    plan.launched = Some(job);
                }
            }
        }
    }

    pub(super) fn note_disk_launch(&self, id: &QueueEntryId) {
        let mut pending = lock(&self.jobs.disk_stops);
        if let Some(plan) = pending.get_mut(id) {
            plan.launched = claimed::records::get(&self.store.state(), id).map(|claim| claim.job);
        }
    }

    fn ready_disk_stops(&self) -> Vec<(ClaimedJob, JobStop)> {
        let mut pending = lock(&self.jobs.disk_stops);
        let state = self.store.state();
        let mut ready = Vec::new();
        pending.retain(|id, plan| {
            if let Some(job) = &plan.launched {
                ready.push((job.clone(), plan.cause.clone()));
                true
            } else {
                super::claiming(&state, id)
            }
        });
        ready
    }

    pub async fn finish_disk_stops(&self, daemon: &dyn Daemon) -> bool {
        let ready = self.ready_disk_stops();
        if ready.is_empty() {
            return lock(&self.jobs.disk_stops).is_empty();
        }
        let stops = ready
            .into_iter()
            .map(|(job, cause)| self.finish_disk_stop(daemon, job, cause));
        join_all(stops).await;
        self.jobs.wake();
        lock(&self.jobs.disk_stops).is_empty()
    }

    async fn finish_disk_stop(&self, daemon: &dyn Daemon, job: ClaimedJob, cause: JobStop) {
        let stopped = self
            .stop_job_to_rerun(daemon, &job.space_id, cause.clone())
            .await;
        let recorded = match stopped {
            Ok(true) => Ok(()),
            Ok(false) => self.cancel_job_to_rerun(daemon, &job, cause).await,
            Err(error) => Err(error),
        };
        match recorded {
            Ok(()) => {
                lock(&self.jobs.disk_stops).remove(&job.id);
            }
            Err(error) => log!("runner: disk stop of {}: {error:#}", job.job.job.name),
        }
    }
}
