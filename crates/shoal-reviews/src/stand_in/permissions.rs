//! The permissions the global config gives.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::config::permissions::Permissions as SpacePermissions;

use super::Recorded;
use crate::daemon::Permissions;

impl Permissions for Recorded {
    fn permissions<'a>(
        &'a self,
        _id: &'a SpaceId,
        _repository: Option<&'a RepositoryId>,
    ) -> BoxFuture<'a, Result<SpacePermissions>> {
        let permissions = (self.settings_now())
            .and_then(|settings| crate::config::permissions::resolve(&settings, None));
        Box::pin(async move { permissions })
    }
}
