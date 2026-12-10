//! No reviews: no head the test polls carries a review status.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_core::config::Effective;
use shoal_daemon_base::{Absent, callers::Caller};
use shoal_forge_types::{ci::commit_status::CommitStatus, items::reference::ItemRef};
use shoal_protocol::model::Workspace;
use shoal_refs::CommitId;

use super::StandIn;
use crate::daemon::Reviews;

impl Reviews for StandIn {
    fn merge_review_required(&self, settings: &Effective, caller: &Caller) -> bool {
        Absent.merge_review_required(settings, caller)
    }

    fn require_merge_review<'a>(
        &'a self,
        owner: &'a Workspace,
        head: &'a CommitId,
    ) -> BoxFuture<'a, Result<()>> {
        Absent.require_merge_review(owner, head)
    }

    fn pull_reviewer<'a>(&'a self, _: &'a ItemRef) -> BoxFuture<'a, Result<Option<Workspace>>> {
        Box::pin(async { Ok(None) })
    }

    fn pr_review_required(&self, settings: &Effective, caller: &Caller) -> bool {
        Absent.pr_review_required(settings, caller)
    }

    fn require_pr_review<'a>(
        &'a self,
        workspace: &'a Workspace,
        head: &'a CommitId,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<()>> {
        Absent.require_pr_review(workspace, head, caller)
    }

    fn head_status<'a>(
        &'a self,
        _: &'a Workspace,
        _: &'a CommitId,
    ) -> BoxFuture<'a, Result<Option<CommitStatus>>> {
        Box::pin(async { Ok(None) })
    }
}
