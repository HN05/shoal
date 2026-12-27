//! Requesting, submitting, cancelling, publishing and vouching for reviews.
use schemars::JsonSchema;
use serde::Deserialize;
use shoal_client::{connection::Daemon, reviews};
use shoal_core::reviews::pending;
use shoal_protocol::{
    agent::{Agent, ModelChoice},
    forge::items::link::LinkKind,
    protocol::ErrorCode,
    reviews::{RequestTarget, Review, ReviewRequest},
    space_names::SpaceSelector,
};

use super::{ERRORS, chosen, numbered};
use crate::{
    current,
    declaration::{Declaration, Effect, Method},
    session::Context,
};

/// Wake the reviewer of the workspace `space` names, else of the client's
/// own, for a review of its committed HEAD, or start one with `agent` and
/// `model`. With `pr`, it reviews that PR instead, in the workspace that
/// owns its head branch where one does, reading it in the registered
/// repository `repository` names, else its URL's, else where the client
/// runs. Its findings arrive as threads.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Request {
    #[serde(default)]
    pub space: Option<SpaceSelector>,
    /// The PR's URL, its selector such as `pr12`, or `pr.` for the PR of
    /// the client's working directory.
    #[serde(default)]
    pub pr: Option<String>,
    #[serde(default)]
    pub repository: Option<String>,
    #[serde(default)]
    pub agent: Option<Agent>,
    #[serde(default)]
    pub model: ModelChoice,
}

impl Declaration for Request {
    const NAME: &'static str = "shoal/reviews/request";
    const CLIENT: Option<&'static str> = Some("shoal_client::reviews::request_review");
    const EFFECT: Effect = Effect::Write;
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = Review;
}

impl Method for Request {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Review> {
        let target = match (self.pr, self.space, self.repository) {
            (Some(_), Some(_), _) => {
                let message = "name the PR or the space to review, not both".to_owned();
                return Err(current::invalid(message));
            }
            (Some(pr), None, repository) => pr_target(context, &pr, repository).await?,
            (None, space, None) => RequestTarget::Space {
                space: current::own_space(context, space).await?,
            },
            (None, _, Some(_)) => {
                let message = "`repository` names a PR's repository; name the PR".to_owned();
                return Err(current::invalid(message));
            }
        };
        let request = ReviewRequest {
            target,
            agent: self.agent,
            model: self.model,
            agent_settings: Default::default(),
            fresh: false,
            publish: false,
        };
        reviews::request_review(request).send(&context.daemon).await
    }
}

/// The review of the PR `text` names, read where [`current::pr_place`]
/// decides; an issue or CI run fails with `invalid_target`.
async fn pr_target<D: Daemon>(
    context: &Context<D>,
    text: &str,
    repository: Option<String>,
) -> anyhow::Result<RequestTarget> {
    let (LinkKind::Pr, item) = current::item_input(context, text).await? else {
        return Err(current::invalid(format!("{text} names no PR to review")));
    };
    let context = current::pr_place(context, repository, &item).await?;
    Ok(RequestTarget::Pr { context, item })
}

/// Submit the caller's pending review of the workspace `space` names with
/// `summary`, approving its work when `approve`. Without `space`, it
/// submits the review of the space the client's working directory is in
/// where [`pending::submits_here`] decides, else the caller's only one.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Submit {
    #[serde(default)]
    pub space: Option<SpaceSelector>,
    #[serde(default)]
    pub approve: bool,
    #[serde(default)]
    pub summary: Option<String>,
}

impl Declaration for Submit {
    const NAME: &'static str = "shoal/reviews/submit";
    const CLIENT: Option<&'static str> = Some("shoal_client::reviews::submit");
    const EFFECT: Effect = Effect::Write;
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = Review;
}

impl Method for Submit {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Review> {
        let space = match self.space {
            Some(space) => Some(current::space(context, space).await?),
            None => pending_here(context, self.approve).await?,
        };
        (reviews::submit(space, self.approve, self.summary))
            .send(&context.daemon)
            .await
    }
}

/// The space the client's working directory is in, where
/// [`pending::submits_here`] submits its review.
async fn pending_here<D: Daemon>(
    context: &Context<D>,
    approves: bool,
) -> anyhow::Result<Option<SpaceSelector>> {
    let Some(SpaceSelector::Id(here)) = current::here(context).await? else {
        return Ok(None);
    };
    let pending_reviews = reviews::pending().send(&context.daemon).await?;
    let submits = pending::submits_here(&pending_reviews, &here, approves);
    Ok(submits.then_some(SpaceSelector::Id(here)))
}

/// Cancel the review `review` names, queued or running, or drop a pending
/// one with its threads; else that of the workspace `space` names, else of
/// the space the client's working directory is in, else the caller's only
/// pending review.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Cancel {
    #[serde(default)]
    pub review: Option<String>,
    #[serde(default)]
    pub space: Option<SpaceSelector>,
}

impl Declaration for Cancel {
    const NAME: &'static str = "shoal/reviews/cancel";
    const CLIENT: Option<&'static str> = Some("shoal_client::reviews::cancel");
    const EFFECT: Effect = Effect::Write;
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = Review;
}

impl Method for Cancel {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Review> {
        let cancelling = match (self.review, self.space) {
            (Some(review), space) => {
                let (workspace, number) = numbered(context, &review, space).await?;
                reviews::cancel(Some(workspace), Some(number))
            }
            (None, Some(space)) => {
                reviews::cancel(Some(current::space(context, space).await?), None)
            }
            (None, None) => match current::here(context).await? {
                Some(here) => reviews::cancel_here(here),
                None => {
                    let pending_reviews = reviews::pending().send(&context.daemon).await?;
                    let only = pending::only_pending(&pending_reviews);
                    let only = only.map_err(|several| current::invalid(several.to_string()))?;
                    let Some(workspace) = only else {
                        let message = "no pending review to cancel; name the review or its space";
                        return Err(current::invalid(message.to_owned()));
                    };
                    reviews::cancel(Some(workspace), None)
                }
            },
        };
        cancelling.send(&context.daemon).await
    }
}

fn sync() -> bool {
    true
}

/// Publish the finished review `review` names, else the latest of the
/// workspace `space` names or of the client's own, to its PR with the
/// other reviews of its series; with `sync`, its findings and their forge
/// threads stay in sync.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Publish {
    #[serde(default)]
    pub review: Option<String>,
    #[serde(default)]
    pub space: Option<SpaceSelector>,
    #[serde(default = "sync")]
    pub sync: bool,
}

impl Declaration for Publish {
    const NAME: &'static str = "shoal/reviews/publish";
    const CLIENT: Option<&'static str> = Some("shoal_client::reviews::publish");
    const EFFECT: Effect = Effect::Write;
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = Vec<Review>;
}

impl Method for Publish {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Vec<Review>> {
        let (workspace, number) = chosen(context, self.review.as_deref(), self.space).await?;
        (reviews::publish(workspace, number, self.sync))
            .send(&context.daemon)
            .await
    }
}

/// Vouch for the review `review` names, whose reviewer an agent
/// influenced, so that it attests its commit again, or withdraw that with
/// `undo`. Only the user vouches.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Vouch {
    /// The review, such as `s12/review3`.
    pub review: String,
    #[serde(default)]
    pub undo: bool,
}

impl Declaration for Vouch {
    const NAME: &'static str = "shoal/reviews/vouch";
    const CLIENT: Option<&'static str> = Some("shoal_client::reviews::vouch");
    const EFFECT: Effect = Effect::Write;
    const TARGET: Option<&'static str> = Some("review");
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = Review;
}

impl Method for Vouch {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Review> {
        let (workspace, number) = numbered(context, &self.review, None).await?;
        (reviews::vouch(workspace, number, self.undo))
            .send(&context.daemon)
            .await
    }
}
