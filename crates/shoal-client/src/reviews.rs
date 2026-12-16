use shoal_protocol::reviews::{Review, ReviewRequest};

use anyhow::{Context, Result};

use crate::connection::{Daemon, Sendable, await_reply, pages};
use shoal_protocol::space_names::SpaceSelector;
use shoal_protocol::{
    protocol::{ReviewMethod, ReviewPiece},
    repository::Selector,
};

pub fn request_review(request: ReviewRequest) -> PreparedReview<Review> {
    PreparedReview::new(ReviewMethod::RequestReview { request })
}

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

/// Cancel `workspace`'s review `number`, else the caller's pending review
/// of `workspace` or its queued or running one.
pub fn cancel(workspace: Option<SpaceSelector>, number: Option<u32>) -> PreparedReview<Review> {
    PreparedReview::new(ReviewMethod::CancelReview {
        workspace,
        number,
        here: false,
    })
}

/// Cancel as [`cancel`] does `workspace`'s review, the one the command
/// runs in, else, with nothing to cancel there, the caller's only pending
/// review.
pub fn cancel_here(workspace: SpaceSelector) -> PreparedReview<Review> {
    PreparedReview::new(ReviewMethod::CancelReview {
        workspace: Some(workspace),
        number: None,
        here: true,
    })
}

/// Publish `workspace`'s finished review `number`, else its latest, to
/// its PR with the other reviews of its series, kept in sync with its
/// forge threads when `sync`.
pub fn publish(
    workspace: SpaceSelector,
    number: Option<u32>,
    sync: bool,
) -> PreparedReview<Vec<Review>> {
    PreparedReview::new(ReviewMethod::PublishReview {
        workspace: Some(workspace),
        number,
        sync,
    })
}

/// Vouch for `workspace`'s review `number` over the influences on its
/// reviewer so far, or withdraw that vouch when `undo`.
pub fn vouch(workspace: SpaceSelector, number: u32, undo: bool) -> PreparedReview<Review> {
    PreparedReview::new(ReviewMethod::VouchReview {
        workspace: Some(workspace),
        number,
        undo,
    })
}

pub fn list(
    workspace: Option<SpaceSelector>,
    repository: Option<Selector>,
) -> PreparedReview<Vec<Review>> {
    PreparedReview::new(ReviewMethod::ListReviews {
        workspace,
        repository,
    })
}

/// `workspace`'s review `number`, else its latest.
pub fn show(workspace: Option<SpaceSelector>, number: Option<u32>) -> PreparedReview<Review> {
    PreparedReview::new(ReviewMethod::ShowReview { workspace, number })
}

/// The number of `workspace`'s review `number`, or of its latest, once it
/// has ended, waiting across daemon restarts.
pub async fn await_ended(
    daemon: &impl Daemon,
    workspace: Option<SpaceSelector>,
    number: Option<u32>,
) -> Result<u32> {
    let method = || ReviewMethod::AwaitReview {
        workspace: workspace.clone(),
        number,
    };
    u32::try_from(await_reply(daemon, method, false).await?)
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
