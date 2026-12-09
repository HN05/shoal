use std::collections::HashSet;

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_ids::space_ids::SpaceId;

use shoal_daemon_base::Absent;
use shoal_protocol::{hub::pool::PooledTask, model::IssueAssignee, space_names::SpaceName};
use shoal_store::Write;

use crate::daemon::{LeftPool, LinkRecords, Links};

/// No space here awaits the activity of what it follows.
pub(super) struct FollowsNothing;

impl Links for FollowsNothing {
    fn awaiting_activity(&self) -> BoxFuture<'_, Result<HashSet<SpaceId>>> {
        Box::pin(async { Ok(HashSet::new()) })
    }

    fn settle_pooled_assignees<'a>(
        &'a self,
        space: &'a SpaceId,
        name: &'a SpaceName,
    ) -> BoxFuture<'a, ()> {
        Absent.settle_pooled_assignees(space, name)
    }

    fn release_pooled_assignees(&self, left: LeftPool) -> BoxFuture<'_, ()> {
        Absent.release_pooled_assignees(left)
    }

    fn claim_assignees<'a>(
        &'a self,
        space: &'a SpaceId,
        assignees: Vec<IssueAssignee>,
    ) -> BoxFuture<'a, Result<()>> {
        Absent.claim_assignees(space, assignees)
    }
}

/// No pooled start links an issue.
pub(crate) struct NoPooledIssues;

impl LinkRecords for NoPooledIssues {
    fn pool_issues(&self, _: &Write<'_>, _: &PooledTask) -> Result<()> {
        Ok(())
    }

    fn grant_issues(&self, _: &Write<'_>, _: &SpaceId) -> Result<Vec<IssueAssignee>> {
        Ok(Vec::new())
    }

    fn hand_over_issues(&self, _: &Write<'_>, _: &SpaceId) -> Result<()> {
        Ok(())
    }

    fn release_issues(&self, _: &Write<'_>, _: &PooledTask) -> Result<Option<LeftPool>> {
        Ok(None)
    }
}
