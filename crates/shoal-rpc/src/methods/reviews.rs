//! Local reviews of a workspace's work, whose findings are threads.
use schemars::JsonSchema;
use serde::Deserialize;
use shoal_client::{connection::Daemon, reviews};
use shoal_protocol::{protocol::ErrorCode, reviews::Review, space_names::SpaceSelector};
use shoal_selectors::{ReviewItem, Reviewed, Selector};

use crate::{
    current,
    declaration::{Declaration, Effect, Method},
    session::Context,
};

pub mod changes;

const ERRORS: &[ErrorCode] = &[ErrorCode::NotFound, ErrorCode::ScopeDenied];

/// The workspace and number of the review `text` names, such as
/// `s12/review3`, or `review3` for one of the space `space` names, else
/// of the client's own.
async fn numbered<D: Daemon>(
    context: &Context<D>,
    text: &str,
    space: Option<SpaceSelector>,
) -> anyhow::Result<(SpaceSelector, u32)> {
    let selector: Selector =
        (text.parse()).map_err(|error| current::invalid(format!("{error:#}")))?;
    let Selector::Review(ReviewItem {
        reviewed: Reviewed::Space(workspace),
        number,
    }) = selector
    else {
        let message = format!("{text} names no review of a space's work, such as s12/review3");
        return Err(current::invalid(message));
    };
    let workspace = match workspace {
        Some(workspace) => SpaceSelector::Number(workspace),
        None => current::own_space(context, space).await?,
    };
    Ok((workspace, number))
}

/// The workspace and number of the review `review` names, else the
/// workspace `space` names, else the client's own, without a number.
async fn chosen<D: Daemon>(
    context: &Context<D>,
    review: Option<&str>,
    space: Option<SpaceSelector>,
) -> anyhow::Result<(SpaceSelector, Option<u32>)> {
    match review {
        Some(review) => {
            let (workspace, number) = numbered(context, review, space).await?;
            Ok((workspace, Some(number)))
        }
        None => Ok((current::own_space(context, space).await?, None)),
    }
}

/// Reviews, newest first: of the workspace `space` names, of the PRs a
/// space without a worktree links in workspaces the caller reads, or of the workspaces of the
/// registered repository `repository` names, such as `r3`; without either,
/// of the space the client's working directory is in, else of all.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct List {
    #[serde(default)]
    pub space: Option<SpaceSelector>,
    #[serde(default)]
    pub repository: Option<String>,
}

impl Declaration for List {
    const NAME: &'static str = "shoal/reviews/list";
    const CLIENT: Option<&'static str> = Some("shoal_client::reviews::list");
    const EFFECT: Effect = Effect::Read;
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = Vec<Review>;
}

impl Method for List {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Vec<Review>> {
        let space = match (self.space, &self.repository) {
            (Some(space), _) => Some(current::space(context, space).await?),
            (None, Some(_)) => None,
            (None, None) => current::here(context).await?,
        };
        let repository = match &self.repository {
            Some(named) => Some(current::repository_selector(context, named).await?),
            None => None,
        };
        reviews::list(space, repository).send(&context.daemon).await
    }
}

/// The review `review` names, such as `s12/review3`, else the latest of
/// the workspace `space` names, else of the client's own.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Show {
    #[serde(default)]
    pub review: Option<String>,
    #[serde(default)]
    pub space: Option<SpaceSelector>,
}

impl Declaration for Show {
    const NAME: &'static str = "shoal/reviews/show";
    const CLIENT: Option<&'static str> = Some("shoal_client::reviews::show");
    const EFFECT: Effect = Effect::Read;
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = Review;
}

impl Method for Show {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Review> {
        let (workspace, number) = chosen(context, self.review.as_deref(), self.space).await?;
        reviews::show(Some(workspace), number)
            .send(&context.daemon)
            .await
    }
}

/// The caller's pending reviews, oldest first, of every machine that runs
/// a space it sees.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Pending {}

impl Declaration for Pending {
    const NAME: &'static str = "shoal/reviews/pending";
    const CLIENT: Option<&'static str> = Some("shoal_client::reviews::pending");
    const EFFECT: Effect = Effect::Read;
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = Vec<Review>;
}

impl Method for Pending {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Vec<Review>> {
        reviews::pending().send(&context.daemon).await
    }
}

/// Wait until the review `review` names, else the latest of the workspace
/// `space` names or of the client's own, ends; that review then.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Await {
    #[serde(default)]
    pub review: Option<String>,
    #[serde(default)]
    pub space: Option<SpaceSelector>,
}

impl Declaration for Await {
    const NAME: &'static str = "shoal/reviews/await";
    const CLIENT: Option<&'static str> = Some("shoal_client::reviews::await_ended");
    const EFFECT: Effect = Effect::Read;
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = Review;
}

impl Method for Await {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Review> {
        let (workspace, number) = chosen(context, self.review.as_deref(), self.space).await?;
        let daemon = &context.daemon;
        let ended = reviews::await_ended(daemon, Some(workspace.clone()), number).await?;
        reviews::show(Some(workspace), Some(ended))
            .send(daemon)
            .await
    }
}
