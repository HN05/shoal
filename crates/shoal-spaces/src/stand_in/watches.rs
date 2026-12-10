//! The watches of spaces, for the tests that read what they queued.
use std::sync::{Arc, Mutex};

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_forge::updates::Edited;
use shoal_forge_types::items::reference::ItemRef;
use shoal_ids::space_ids::SpaceId;
use shoal_refs::BranchName;

use crate::daemon::Watches;

/// The merge conflicts queued for workspaces' branches, each with its
/// message, in the order they were queued.
#[derive(Clone, Default)]
pub(crate) struct Queued(pub(crate) Arc<Mutex<Vec<(SpaceId, String)>>>);

impl Watches for Queued {
    fn queue_branch_conflict<'a>(
        &'a self,
        id: &'a SpaceId,
        _: &'a BranchName,
        message: String,
    ) -> BoxFuture<'a, Result<()>> {
        self.0.lock().unwrap().push((id.clone(), message));
        Box::pin(async { Ok(()) })
    }

    fn record_shoal_edit<'a>(&'a self, _: &'a ItemRef, _: Edited) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }

    fn record_space_edit<'a>(
        &'a self,
        _: &'a SpaceId,
        _: &'a ItemRef,
        _: Edited,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }
}
