//! No workspace's usage sample.
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::model::WorkspaceUsage;

use crate::daemon::Usage;

/// No workspace has a usage sample yet.
pub(super) struct Unsampled;

impl Usage for Unsampled {
    fn workspace_usage(&self, _: &SpaceId) -> Option<WorkspaceUsage> {
        None
    }

    fn workspace_container_memory(&self, _: &SpaceId) -> Option<u64> {
        None
    }
}
