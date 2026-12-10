//! Requests about reviews, written by a reviewer agent or by the caller.
use shoal_protocol::reviews::{Review, ReviewId, ReviewRequest};

use anyhow::{Context, Result};

use crate::connection::{Daemon, Sendable, await_reply, pages, request};
use shoal_protocol::space_names::SpaceSelector;
use shoal_protocol::{
    protocol::{ReviewMethod, ReviewPiece},
    repository::Selector,
};

/// Wake the reviewer of `request`'s target, or start one, for the review
/// it asks for.
pub fn request_review(request: ReviewRequest) -> PreparedReview<Review> {
    PreparedReview::new(ReviewMethod::RequestReview { request })
}

/// The caller's pending reviews, oldest first.
pub fn pending() -> PreparedReview<Vec<Review>> {
    PreparedReview::new(ReviewMethod::PendingReviews)
}

/// Submit the caller's pending review of `workspace`, else its only one,
/// with `summary`, approving the work when `approve`.
pub fn submit(
    workspace: Option<SpaceSelector>,
    approve: bool,
    summary: Option<String>,
) -> PreparedReview<Review> {
    PreparedReview::new(ReviewMethod::SubmitReview {
        workspace,
        approve,
        summary,
    })
}

/// Cancel the review `id`, or the caller's pending review of `workspace`
/// or its queued or running one.
pub fn cancel(workspace: Option<SpaceSelector>, id: Option<ReviewId>) -> PreparedReview<Review> {
    PreparedReview::new(ReviewMethod::CancelReview {
        workspace,
        id,
        here: false,
    })
}

/// Cancel as [`cancel`] does `workspace`'s review, the one the command
/// runs in, else, with nothing to cancel there, the caller's only pending
/// review.
pub fn cancel_here(workspace: SpaceSelector) -> PreparedReview<Review> {
    PreparedReview::new(ReviewMethod::CancelReview {
        workspace: Some(workspace),
        id: None,
        here: true,
    })
}

/// Vouch for the review `id` over the influences on its reviewer so far,
/// or withdraw that vouch when `undo`.
pub fn vouch(id: ReviewId, undo: bool) -> PreparedReview<Review> {
    PreparedReview::new(ReviewMethod::VouchReview {
        workspace: None,
        id,
        undo,
    })
}

/// The reviews of `workspace` or `repository`, or every review, newest first.
pub fn list(
    workspace: Option<SpaceSelector>,
    repository: Option<Selector>,
) -> PreparedReview<Vec<Review>> {
    PreparedReview::new(ReviewMethod::ListReviews {
        workspace,
        repository,
    })
}

/// The review `id`, or `workspace`'s latest.
pub fn show(workspace: Option<SpaceSelector>, id: Option<ReviewId>) -> PreparedReview<Review> {
    PreparedReview::new(ReviewMethod::ShowReview { workspace, id })
}

/// The ID of the review `id`, or of `workspace`'s latest, once it has
/// ended, waiting across daemon restarts.
pub async fn await_ended(
    daemon: &impl Daemon,
    workspace: Option<SpaceSelector>,
    id: Option<ReviewId>,
) -> Result<ReviewId> {
    let method = || ReviewMethod::AwaitReview {
        workspace: workspace.clone(),
        id,
    };
    ReviewId::try_from(await_reply(daemon, method, false).await?)
}

/// Refuse a PR for `workspace` that `[review] require_for_pr` holds back
/// until a finished review covers HEAD.
pub async fn check_pr_gate(daemon: &impl Daemon, workspace: SpaceSelector) -> Result<()> {
    request(daemon, ReviewMethod::CheckPrGate { workspace }).await
}

/// A review request built before it is sent. Its answer, a review or a
/// listing of them, comes in pieces of JSON.
pub struct PreparedReview<T> {
    method: ReviewMethod,
    answer: std::marker::PhantomData<fn() -> T>,
}

impl<T> PreparedReview<T> {
    fn new(method: ReviewMethod) -> Self {
        Self {
            method,
            answer: std::marker::PhantomData,
        }
    }
}

impl<T: serde::de::DeserializeOwned> PreparedReview<T> {
    pub async fn send(self, daemon: &impl Daemon) -> Result<T> {
        reassembled(daemon, self.method).await
    }
}

impl<T> Sendable for PreparedReview<T> {
    fn into_operation(self) -> shoal_protocol::protocol::Operation {
        self.method.into()
    }
}

async fn reassembled<T: serde::de::DeserializeOwned>(
    daemon: &impl Daemon,
    method: ReviewMethod,
) -> Result<T> {
    let pieces = pages::<ReviewPiece>(daemon, method).await?;
    let json: String = pieces.into_iter().map(|piece| piece.0).collect();
    serde_json::from_str(&json).context("the daemon sent an invalid review")
}
