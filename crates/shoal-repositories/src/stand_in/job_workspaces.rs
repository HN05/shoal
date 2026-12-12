//! Job workspaces that run on the host until a test runs one's job in its
//! containers.
use shoal_ids::space_ids::SpaceId;

use super::Recorded;
use crate::daemon::JobWorkspaces;

impl Recorded {
    /// Run the CI job of the workspace `id` in its containers.
    pub(crate) fn run_job_in_containers(&self, id: &SpaceId) {
        self.container_jobs.lock().unwrap().push(id.clone());
    }
}

impl JobWorkspaces for Recorded {
    fn job_in_workspace_containers(&self, id: &SpaceId) -> bool {
        self.container_jobs.lock().unwrap().contains(id)
    }
}
