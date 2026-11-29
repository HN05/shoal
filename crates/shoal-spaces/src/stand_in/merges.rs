//! The merges of spaces' PRs, for the tests whose spaces open none.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::Absent;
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

    fn follow_pushed_merge(&self, pushed: PushedMerge) -> BoxFuture<'_, Result<()>> {
        Merges::follow_pushed_merge(&Absent, pushed)
    }

    fn awaits_merge_runs<'a>(&'a self, _: &'a SpaceId) -> BoxFuture<'a, Result<bool>> {
        Box::pin(async { Ok(Default::default()) })
    }

    fn merged_unseen<'a>(&'a self, _: &'a SpaceId) -> BoxFuture<'a, Result<bool>> {
        Box::pin(async { Ok(Default::default()) })
    }

    /// Always the local merge: no space here links a PR.
    fn merge_path<'a>(&'a self, _: &'a SpaceSelector) -> BoxFuture<'a, Result<MergePath>> {
        Box::pin(async { Ok(MergePath::Local) })
    }
}
