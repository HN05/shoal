use shoal_daemon_base::run_usage::{Jobs, RunKey, expected_jobs};
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::runs::Estimate;

use super::concurrency::PerJob;
use crate::Agents;

impl Agents {
    /// Without memory readings nothing could size a run's jobs, and without
    /// an estimate nothing says what a job costs.
    pub fn per_job(
        &self,
        state: &shoal_store::State,
        (repository, key): (&RepositoryId, &RunKey),
        estimate: Option<Estimate>,
    ) -> Option<PerJob> {
        self.per_job_of(estimate, expected_jobs(state, repository, key, None))
    }

    /// [`Self::per_job`] of a key whose runs show `jobs`.
    pub fn per_job_of(&self, estimate: Option<Estimate>, jobs: Jobs) -> Option<PerJob> {
        let estimate =
            estimate.filter(|_| self.config.current().machine.overload.memory.enabled)?;
        Some(PerJob::of(&estimate, jobs, crate::capacity::cores()))
    }
}
