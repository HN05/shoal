//! The reviews the spaces' gates require.
use anyhow::{Context as _, Result};
use futures_util::future::BoxFuture;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::approvals::ApprovalRequest;
use shoal_protocol::model::Workspace;
use shoal_protocol::reviews::{InfluenceKind, ReviewId, ReviewRequest};
use shoal_refs::CommitId;
use shoal_spaces::daemon::{ReviewGate, ReviewerToStart};

use crate::daemon::{Manager, scope::Caller};

/// The reviews' gate the spaces' `gate` is.
pub(super) fn review_gate(gate: ReviewGate) -> shoal_reviews::required::Gate {
    match gate {
        ReviewGate::Ready => shoal_reviews::required::Gate::Ready,
        ReviewGate::Merge => shoal_reviews::required::Gate::Merge,
    }
}

impl shoal_spaces::daemon::Reviews for Manager {
    fn check_review<'a>(
        &'a self,
        workspace: &'a Workspace,
        gate: ReviewGate,
        head: &'a CommitId,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(
            self.reviews
                .check(self, workspace, review_gate(gate), head, caller),
        )
    }

    fn request_reviewer<'a>(
        &'a self,
        request: ReviewRequest,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<ReviewerToStart>> {
        Box::pin(self.request_new_reviewer(request, caller))
    }

    fn record_influence_on<'a>(
        &'a self,
        caller: &'a Caller,
        reviewer: &'a SpaceId,
        kind: InfluenceKind,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.reviews.record_influence_on(caller, reviewer, kind))
    }

    fn drop_reviewer_request(&self, review: ReviewId) -> BoxFuture<'_, Result<()>> {
        Box::pin(self.reviews.drop_request(review))
    }

    fn ensure_no_review_written<'a>(&'a self, spaces: &'a [SpaceId]) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.reviews.ensure_no_review_written(spaces))
    }
}

impl Manager {
    /// Request `request` of a new reviewer for `caller`: the workspace it
    /// made, with the agent to start there.
    async fn request_new_reviewer(
        &self,
        request: ReviewRequest,
        caller: &Caller,
    ) -> Result<ReviewerToStart> {
        let requested = self.reviews.request(self, caller, request).await?;
        let start = (requested.start).context("a request for a new reviewer made none")?;
        Ok(ReviewerToStart {
            review: requested.review.id,
            space: start.space,
            agent: start.agent,
            model: start.model,
            task: start.task,
        })
    }
}

impl shoal_spaces::daemon::Gate for Manager {
    fn ensure_gate_hears<'a>(&'a self, request: &'a ApprovalRequest) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.gate.ensure_gate_hears(self, request))
    }
}
