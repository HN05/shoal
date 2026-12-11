//! The records of the fixture's one workspace.
use anyhow::Result;
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::SpaceName;
use shoal_store::Read;

use crate::daemon::SpaceRecords;

/// The fixture's workspace is the only space.
pub(super) struct OneWorkspace;

impl SpaceRecords for OneWorkspace {
    fn space_name(&self, _db: &Read<'_>, id: &SpaceId) -> Result<Option<SpaceName>> {
        Ok((id.as_str() == "workspace").then(|| "worker".into()))
    }

    fn space_repository(&self, _db: &Read<'_>, id: &SpaceId) -> Result<Option<RepositoryId>> {
        Ok((id.as_str() == "workspace").then(|| "repo".into()))
    }
}
