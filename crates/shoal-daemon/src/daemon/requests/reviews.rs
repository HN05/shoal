//! The daemon's answers to [`ReviewMethod`] requests, who may send them, and
//! what each requires of the space it acts on.
use std::sync::Arc;

use anyhow::{Result, ensure};
use shoal_daemon_base::callers::Requester as _;
use shoal_daemon_base::callers::reach::{Need, Reading};

use super::super::{
    Manager,
    answer::Answer,
    scope::{Caller, Scoped},
    target_checks::{Checked, TargetCheck},
};
use crate::protocol::{self, Body, ReviewMethod, ReviewPiece};
use shoal_protocol::reviews::{RequestTarget, Review, ReviewId};
use shoal_protocol::scope_tokens::ScopeToken;
use shoal_protocol::space_names::SpaceSelector;
use shoal_reviews::written::Pending;
use shoal_reviews::written::Writer;

pub(super) async fn handle(
    manager: &Arc<Manager>,
    method: ReviewMethod,
    caller: &Caller,
    scope: Option<&ScopeToken>,
) -> Result<Answer> {
    let (reviews, daemon) = (&manager.reviews, &**manager);
    let viewer = Writer::of_party(&caller.space_id);
    let forwarded = super::forwarded::from_elsewhere(manager, scope);
    let pending = Pending::new(&manager.reviews, &**manager, caller, forwarded);
    let shown = match method {
        ReviewMethod::RequestReview { request } => pieces(
            async {
                let requested = reviews.request(daemon, caller, request).await?;
                if let Some(start) = requested.start {
                    crate::daemon::review_service::start_reviewer(manager, start).await?;
                }
                Ok(requested.review)
            }
            .await,
        ),
        ReviewMethod::AwaitReview { workspace, number } => {
            let (manager, reviews) = (manager.clone(), manager.reviews.clone());
            return Ok(Answer::wait(async move {
                let workspace = named(workspace)?;
                let id = match number {
                    Some(number) => reviews.by_number(&*manager, &workspace, number).await?,
                    None => reviews.latest(&*manager, &workspace).await?.id,
                };
                Ok(Body::ReviewNumber(
                    reviews.wait(&*manager, id).await?.number,
                ))
            }));
        }
        ReviewMethod::SubmitReview {
            workspace,
            approve,
            summary,
        } => pieces(match (reviewing(manager, caller).await?, workspace) {
            // A reviewer submits the review it is asked for.
            (Some(id), _) => reviews.submit_reviewing(daemon, id, approve, summary).await,
            (None, Some(workspace)) => {
                (reviews.submit(daemon, &workspace, viewer, approve, summary)).await
            }
            (None, None) => pending.submit_only(approve, summary).await,
        }),
        ReviewMethod::PendingReviews => pieces(pending.reviews().await),
        ReviewMethod::CancelReview {
            workspace,
            number,
            here,
        } => {
            let by = caller.space_id.clone().unless_root();
            pieces(
                async {
                    match (workspace, number, here) {
                        (Some(workspace), None, true) => pending.cancel_here(&workspace).await,
                        (workspace, None, _) => {
                            reviews.cancel(daemon, workspace.as_ref(), None, by).await
                        }
                        (workspace, Some(number), _) => {
                            let workspace = named(workspace)?;
                            let id = reviews.by_number(daemon, &workspace, number).await?;
                            reviews.cancel(daemon, Some(&workspace), Some(id), by).await
                        }
                    }
                }
                .await,
            )
        }
        ReviewMethod::PublishReview {
            workspace,
            number,
            sync,
        } => pieces(
            async {
                let workspace = named(workspace)?;
                let id = match number {
                    Some(number) => reviews.by_number(daemon, &workspace, number).await?,
                    None => reviews.newest(daemon, caller, &workspace).await?,
                };
                let mut seen = Vec::new();
                for review in reviews.publish(daemon, id, sync).await? {
                    seen.push(seen_by(manager, caller, review).await?);
                }
                Ok(seen)
            }
            .await,
        ),
        ReviewMethod::ListReviews {
            workspace,
            repository,
        } => pieces(
            async {
                let ids = (reviews.workspaces(daemon, workspace.as_ref(), repository)).await?;
                let mut seen = Vec::new();
                for review in reviews.list(daemon, ids).await? {
                    seen.push(seen_by(manager, caller, review).await?);
                }
                Ok(seen)
            }
            .await,
        ),
        ReviewMethod::VouchReview {
            workspace,
            number,
            undo,
        } => pieces(
            async {
                ensure!(
                    caller.vouches_for_reviews(),
                    "only the user vouches for a review, since it then attests the work of \
                     whoever influenced its reviewer"
                );
                let id = reviews
                    .by_number(daemon, &named(workspace)?, number)
                    .await?;
                seen_by(manager, caller, reviews.vouch(daemon, id, undo).await?).await
            }
            .await,
        ),
        ReviewMethod::ShowReview { workspace, number } => pieces(
            async {
                let workspace = named(workspace)?;
                let review = match number {
                    Some(number) => {
                        let id = reviews.by_number(daemon, &workspace, number).await?;
                        reviews.review(daemon, id).await?
                    }
                    None => reviews.latest(daemon, &workspace).await?,
                };
                seen_by(manager, caller, review).await
            }
            .await,
        ),
    };
    Ok(Answer::pages(shown, Body::ReviewPieces))
}

/// Reviews as pieces of their JSON, each fitting a frame: one review's
/// threads may outgrow a frame of their own.
fn pieces<T: serde::Serialize>(shown: Result<T>) -> Result<Vec<ReviewPiece>> {
    let json = serde_json::to_string(&shown?)?;
    Ok(protocol::text_pieces(&json)
        .into_iter()
        .map(ReviewPiece)
        .collect())
}

/// `review` as `caller`, the root at space 0 too, sees it: with only the
/// pending comments `caller` reads as threads.
pub(in crate::daemon) async fn seen_by(
    manager: &Manager,
    caller: &Caller,
    mut review: Review,
) -> Result<Review> {
    let mut read = Vec::new();
    for thread in std::mem::take(&mut review.threads) {
        if manager
            .coordination
            .reads_held(manager, caller, &thread)
            .await?
        {
            read.push(thread);
        }
    }
    review.threads = read;
    Ok(review)
}

/// The review `caller` writes as a reviewer, none for the user and any
/// space that writes none.
async fn reviewing(manager: &Manager, caller: &Caller) -> Result<Option<ReviewId>> {
    match caller.space_id.is_root() {
        true => Ok(None),
        false => manager.reviews.reviewing(&caller.space_id).await,
    }
}

/// The workspace whose reviews a request names.
fn named(workspace: Option<SpaceSelector>) -> Result<SpaceSelector> {
    workspace.ok_or_else(|| anyhow::anyhow!("name the workspace whose review to act on"))
}

impl Checked for ReviewMethod {
    fn target_check(&self) -> Option<TargetCheck> {
        match self {
            // Its reviews are the caller's own.
            Self::PendingReviews => None,
            Self::RequestReview { .. }
            | Self::SubmitReview { .. }
            | Self::CancelReview { .. }
            | Self::PublishReview { .. }
            | Self::ListReviews { .. }
            | Self::ShowReview { .. }
            | Self::AwaitReview { .. }
            | Self::VouchReview { .. } => Some(TargetCheck::Space),
        }
    }
}

impl Scoped for ReviewMethod {
    async fn scope(
        &mut self,
        manager: &Manager,
        caller: &Caller,
    ) -> Result<Option<&mut SpaceSelector>> {
        Ok(match self {
            ReviewMethod::CancelReview { workspace, .. }
            | ReviewMethod::PublishReview { workspace, .. }
            | ReviewMethod::ShowReview { workspace, .. }
            | ReviewMethod::AwaitReview { workspace, .. }
            | ReviewMethod::VouchReview { workspace, .. } => Some(caller.own_by_default(workspace)),
            ReviewMethod::RequestReview { request } => match &mut request.target {
                RequestTarget::Space { space } => Some(space),
                // A PR is read in its context's space, which the caller
                // reaches, or a repository's checkout of its own.
                RequestTarget::Pr { context, .. } => {
                    super::items::read_context_space(manager, caller, context).await?
                }
            },
            ReviewMethod::PendingReviews => None,
            // Without a workspace, it is the caller's own review.
            ReviewMethod::SubmitReview { workspace, .. } => workspace.as_mut(),
            ReviewMethod::ListReviews {
                workspace,
                repository,
            } => {
                if repository.is_some() && workspace.is_none() {
                    anyhow::bail!(
                        "a repository's listing names no space to check; name a workspace to list its reviews"
                    );
                }
                Some(caller.own_by_default(workspace))
            }
        })
    }

    fn need(&self) -> Need {
        match self {
            ReviewMethod::ListReviews { .. }
            | ReviewMethod::ShowReview { .. }
            | ReviewMethod::AwaitReview { .. } => Need::Read(Reading::Recording),
            ReviewMethod::PendingReviews => Need::ReadControlled(Reading::Only),
            ReviewMethod::RequestReview { .. }
            | ReviewMethod::SubmitReview { .. }
            | ReviewMethod::CancelReview { .. }
            | ReviewMethod::PublishReview { .. }
            | ReviewMethod::VouchReview { .. } => Need::Control,
        }
    }
}

#[cfg(test)]
mod tests;
