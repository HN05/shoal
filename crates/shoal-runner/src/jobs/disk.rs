use super::{ClaimedJob, JobStop, claimed, lock};
use crate::{Runner, daemon::Daemon, log};
use futures_util::future::join_all;

impl Runner {
    pub fn plan_disk_stops(&self, cause: JobStop) {
        let state = self.store.state();
        let mut pending = lock(&self.jobs.disk_stops);
        for job in claimed::claims(&state) {
            if job.execution_id.as_ref().is_some_and(|id| {
                shoal_store::find_execution(&state, id).is_ok_and(|execution| execution.is_some())
            }) {
                pending
                    .entry(job.id.clone())
                    .or_insert_with(|| (job, cause.clone()));
            }
        }
    }

    pub async fn finish_disk_stops(&self, daemon: &dyn Daemon) -> bool {
        let pending = lock(&self.jobs.disk_stops).clone();
        if pending.is_empty() {
            return true;
        }
        let stops = pending
            .into_values()
            .map(|(job, cause)| self.finish_disk_stop(daemon, job, cause));
        join_all(stops).await;
        self.jobs.wake();
        lock(&self.jobs.disk_stops).is_empty()
    }

    async fn finish_disk_stop(&self, daemon: &dyn Daemon, job: ClaimedJob, cause: JobStop) {
        let stopped = self
            .stop_job_to_rerun(daemon, &job.workspace_id, cause.clone())
            .await;
        let recorded = match stopped {
            Ok(true) => Ok(()),
            Ok(false) => self.cancel_job_to_rerun(&job, cause).await,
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
