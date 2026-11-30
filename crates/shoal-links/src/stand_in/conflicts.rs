//! The conflict checks of the stand-in's workspaces, which list no
//! sensitive files unless the config the test gives does.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_protocol::{model::ConflictCheck, space_names::SpaceSelector};

use super::StandIn;
use crate::daemon::Conflicts;

impl Conflicts for StandIn {
    /// None for a check of only sensitive files, where the config lists
    /// none; a test that checks more supplies its own.
    fn watched_conflicts<'a>(
        &'a self,
        _: &'a SpaceSelector,
        only_sensitive: bool,
    ) -> BoxFuture<'a, Result<Option<ConflictCheck>>> {
        let none_listed = self
            .given_settings()
            .map(|settings| settings.conflicts.sensitive.is_empty());
        Box::pin(async move {
            assert!(
                only_sensitive && none_listed?,
                "Conflicts::watched_conflicts checks files: the test supplies no Conflicts"
            );
            Ok(None)
        })
    }
}
