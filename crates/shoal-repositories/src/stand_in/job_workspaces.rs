use futures_util::future::BoxFuture;
use shoal_daemon_base::containers::WorkspaceContainerJobs;
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};

use super::Recorded;
use crate::daemon::JobWorkspaces;

impl Recorded {
    pub(crate) fn run_job_in_containers(&self, id: &SpaceId) {
        self.container_jobs.lock().unwrap().push(id.clone());
    }
}

impl JobWorkspaces for Recorded {
    fn runs_workspace_containers<'a>(
        &'a self,
        _: &'a RepositoryId,
    ) -> BoxFuture<'a, WorkspaceContainerJobs> {
        let runs = match self.container_jobs.lock().unwrap().is_empty() {
            true => WorkspaceContainerJobs::RunsNone,
            false => WorkspaceContainerJobs::Runs,
        };
        Box::pin(async move { runs })
    }

    fn job_in_workspace_containers(&self, id: &SpaceId) -> bool {
        self.container_jobs.lock().unwrap().contains(id)
    }
}
