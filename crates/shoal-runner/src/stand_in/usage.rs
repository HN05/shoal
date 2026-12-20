use shoal_daemon_base::containers::ContainerUsage;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::model::WorkspaceUsage;

use crate::daemon::{Usage, WorkspaceSample};

pub(super) struct Unsampled;

impl Usage for Unsampled {
    fn workspace_usage(&self, _: &SpaceId) -> Option<WorkspaceUsage> {
        None
    }

    fn workspace_containers(&self, _: &SpaceId) -> Option<ContainerUsage> {
        None
    }

    fn workspace_sample(&self, _: &SpaceId) -> Option<WorkspaceSample> {
        None
    }
}
