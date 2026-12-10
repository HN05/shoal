//! No workspace's usage sample.
use shoal_curves::Programs;
use shoal_daemon_base::containers::ContainerUsage;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::model::WorkspaceUsage;

use crate::daemon::Usage;

/// No workspace has a usage sample yet.
pub(super) struct Unsampled;

impl Usage for Unsampled {
    fn workspace_usage(&self, _: &SpaceId) -> Option<WorkspaceUsage> {
        None
    }

    fn workspace_containers(&self, _: &SpaceId) -> Option<ContainerUsage> {
        None
    }

    fn workspace_programs(&self, _: &SpaceId) -> Programs {
        Programs::new()
    }
}
