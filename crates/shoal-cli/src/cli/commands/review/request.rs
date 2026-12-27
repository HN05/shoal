use anyhow::Result;

use crate::cli::args::{
    ItemArg,
    changes::{ReviewRequestArgs, ToReview},
};
use crate::cli::ui::{self, Acting, Fallback};
use crate::cli::{
    context::CommandContext,
    leaf::{Effect, LeafCommand},
};
use crate::client::reviews;
use crate::forge::items::link::ItemKind;
use crate::reviews::{RequestTarget, Review, ReviewRequest};
use shoal_protocol::space_names::SpaceSelector;

impl LeafCommand for ReviewRequestArgs {
    const PATH: &'static [&'static str] = &["review", "request"];
    const EFFECT: Effect = Effect::Action;
    type Output = Review;
}

pub(super) async fn request(
    ctx: &CommandContext<ReviewRequestArgs>,
    args: ReviewRequestArgs,
) -> Result<i32> {
    let request = ReviewRequest {
        target: target(ctx, args.target, args.pr, args.repository).await?,
        agent: args.agent,
        model: args.model.into(),
        agent_settings: Default::default(),
        fresh: false,
        publish: false,
    };
    let review = reviews::request_review(request).send(&ctx.paths).await?;
    ctx.emit(&requested(&review), review)?;
    Ok(0)
}

fn requested(review: &Review) -> String {
    let head = review.head.as_ref().map_or("", |head| head.short());
    let selector = review.selector();
    format!(
        "{selector} of {} at {head}: {} by {}. Its findings arrive as a message; \
         shoal watch {selector} waits for them.",
        review.workspace,
        review.status(),
        review.author.label()
    )
}

pub(super) fn requesting() -> Acting {
    Acting::request(|space| reviews::request_review(space_request(space)))
}

fn space_request(space: SpaceSelector) -> ReviewRequest {
    ReviewRequest {
        target: RequestTarget::Space { space },
        agent: None,
        model: Default::default(),
        agent_settings: Default::default(),
        fresh: false,
        publish: false,
    }
}

/// What the arguments ask to review: the PR they name, read
/// in the repository `--repo` names or the URL's, else a space.
async fn target(
    ctx: &CommandContext<ReviewRequestArgs>,
    given: Option<ToReview>,
    pr: Option<ItemArg>,
    repository: Option<String>,
) -> Result<RequestTarget> {
    let (space, pr) = match given {
        Some(ToReview::Pr(pr)) => (None, Some(pr)),
        Some(ToReview::Space(space)) => (Some(space), pr),
        None => (None, pr),
    };
    let item = match pr {
        Some(pr) => pr.resolve(ctx).await?,
        None => {
            anyhow::ensure!(
                repository.is_none(),
                "--repo selects the repository of a PR; pass --pr or a URL"
            );
            let requesting = requesting();
            let fallback = Fallback::Picker(&requesting);
            let space = ui::select_space(ctx, space, fallback).await?;
            return Ok(RequestTarget::Space { space });
        }
    };
    let hint = "shoal review request <url> --repo <repository>";
    let issues =
        super::super::issues::item_repository(ctx, ItemKind::Pr, Some(&item), repository, hint);
    let repo = issues.await?;
    let context = super::super::issues::read_context(ctx, &repo).await?;
    Ok(RequestTarget::Pr { context, item })
}

#[cfg(test)]
mod tests;
