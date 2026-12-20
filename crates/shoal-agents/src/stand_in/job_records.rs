//! The CI runner's records: the workspaces a test records a job running in.
use std::collections::HashSet;

use shoal_daemon_base::Absent;
use shoal_ids::space_ids::SpaceId;

use super::Recorded;
use crate::daemon::JobRecords;

impl JobRecords for Recorded {
    /// A test's job spaces change in memory.
    fn admission_interests(&self) -> Vec<shoal_store::watches::Interest> {
        Vec::new()
    }

    fn recorded_job_spaces(&self, _: &shoal_store::State) -> HashSet<SpaceId> {
        self.job_spaces.lock().unwrap().clone()
    }

    fn runners_registered(&self, state: &shoal_store::State) -> bool {
        Absent.runners_registered(state)
    }
}
