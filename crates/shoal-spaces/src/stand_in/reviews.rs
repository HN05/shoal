//! The reviews of workspaces, for the tests that review none.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::model::Workspace;
use shoal_refs::CommitId;

use crate::daemon::{ReviewGate, ReviewerToStart, Reviews};
use crate::scope::Caller;
use shoal_daemon_base::Absent;
use shoal_protocol::reviews::{InfluenceKind, ReviewId, ReviewRequest};

/// Workspaces that no review covers or requires.
pub(crate) struct Unreviewed;

impl Reviews for Unreviewed {
    fn check_review<'a>(
        &'a self,
        _: &'a Workspace,
        _: ReviewGate,
        _: &'a CommitId,
        _: &'a Caller,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }

    fn request_reviewer<'a>(
        &'a self,
        request: ReviewRequest,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<ReviewerToStart>> {
        Reviews::request_reviewer(&Absent, request, caller)
    }

    fn record_influence_on<'a>(
        &'a self,
        caller: &'a Caller,
        reviewer: &'a SpaceId,
        kind: InfluenceKind,
    ) -> BoxFuture<'a, Result<()>> {
        Reviews::record_influence_on(&Absent, caller, reviewer, kind)
    }

    fn drop_reviewer_request(&self, _: ReviewId) -> BoxFuture<'_, Result<()>> {
        Box::pin(async { Ok(()) })
    }

    fn ensure_no_review_written<'a>(&'a self, _: &'a [SpaceId]) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }
}
