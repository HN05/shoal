use shoal_daemon_base::run_usage::{RunKey, expected_jobs};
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
        let estimate =
            estimate.filter(|_| self.config.current().machine.overload.memory.enabled)?;
        let jobs = expected_jobs(state, repository, key);
        Some(PerJob::of(&estimate, jobs, crate::capacity::cores()))
    }
}
