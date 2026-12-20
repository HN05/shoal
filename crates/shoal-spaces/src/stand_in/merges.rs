//! The merges of spaces' PRs, for the tests whose spaces open none.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::model::{MergePath, MergeWarning};
use shoal_protocol::space_names::SpaceSelector;

use crate::daemon::{Merges, PushedMerge};

/// Spaces whose work merges locally: none links a PR.
pub(crate) struct Unmerged;

impl Merges for Unmerged {
    fn branch_merge_warning<'a>(
        &'a self,
        _: &'a SpaceSelector,
    ) -> BoxFuture<'a, Result<Option<MergeWarning>>> {
        Box::pin(async { Ok(Default::default()) })
    }

    /// Follows no runs, as where `[pr] watch_merge_runs` is off.
    fn follow_pushed_merge(&self, _: PushedMerge) -> BoxFuture<'_, Result<()>> {
        Box::pin(async { Ok(()) })
    }

    fn merged_unseen<'a>(&'a self, _: &'a SpaceId) -> BoxFuture<'a, Result<bool>> {
        Box::pin(async { Ok(Default::default()) })
    }

    /// Always the local merge: no space here links a PR.
    fn merge_path<'a>(&'a self, _: &'a SpaceSelector) -> BoxFuture<'a, Result<MergePath>> {
        Box::pin(async { Ok(MergePath::Local) })
    }
}
