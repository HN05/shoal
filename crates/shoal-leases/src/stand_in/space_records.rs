//! The records of the fixture's one workspace.
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::SpaceName;
use shoal_store::State;

use crate::daemon::SpaceRecords;

/// The fixture's workspace is the only space.
pub(super) struct OneWorkspace;

impl SpaceRecords for OneWorkspace {
    fn space_name(&self, _: &State, id: &SpaceId) -> Option<SpaceName> {
        (id.as_str() == "workspace").then(|| "worker".into())
    }

    fn space_repository(&self, _: &State, id: &SpaceId) -> Option<RepositoryId> {
        (id.as_str() == "workspace").then(|| "repo".into())
    }
}
