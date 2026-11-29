//! The reviews of workspaces, for the tests that review none.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::Absent;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::model::Workspace;
use shoal_protocol::reviews::CarriedReview;
use shoal_refs::CommitId;

use crate::daemon::{ReviewGate, Reviews};
use crate::scope::Caller;

/// Workspaces that no review covers or requires.
pub(crate) struct Unreviewed;

impl Reviews for Unreviewed {
    fn check_review<'a>(
        &'a self,
        _: &'a Workspace,
        _: ReviewGate,
        _: &'a CommitId,
        _: Option<&'a Caller>,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }

    fn require_review<'a>(
        &'a self,
        _: &'a Workspace,
        _: ReviewGate,
        _: &'a CommitId,
        _: Option<&'a Caller>,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }

    fn queue_unreviewed(&self, error: anyhow::Error) -> BoxFuture<'_, anyhow::Error> {
        Reviews::queue_unreviewed(&Absent, error)
    }

    fn pending_review<'a>(
        &'a self,
        _: &'a SpaceId,
    ) -> BoxFuture<'a, Result<Option<CarriedReview>>> {
        Box::pin(async { Ok(Default::default()) })
    }

    fn queue_carried_review<'a>(
        &'a self,
        id: &'a SpaceId,
        review: CarriedReview,
    ) -> BoxFuture<'a, Result<()>> {
        Reviews::queue_carried_review(&Absent, id, review)
    }

    fn stop_reviews<'a>(&'a self, _: &'a SpaceId) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }
}
