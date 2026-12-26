use anyhow::{Result, bail};

use crate::cli::args::{ItemArg, changes::ReviewRequestArgs};
use crate::cli::ui::{self, Acting, Fallback};
use crate::cli::{
    context::CommandContext,
    leaf::{Effect, LeafCommand},
};
use crate::client::reviews;
use crate::forge::{
    IssueInput,
    items::{
        link::{ItemKind, LinkKind},
        reference::ItemRef,
    },
};
use crate::reviews::{RequestTarget, Review, ReviewRequest};
use shoal_protocol::space_names::SpaceSelector;
use shoal_selectors::Current;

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
        fresh: false,
        publish: false,
    }
}

/// What the arguments ask to review: the PR `--pr` or a URL names, read
/// in the repository `--repo` names or the URL's, else a space.
async fn target(
    ctx: &CommandContext<ReviewRequestArgs>,
    given: Option<String>,
    pr: Option<ItemArg>,
    repository: Option<String>,
) -> Result<RequestTarget> {
    let pr = match given.as_deref().and_then(Current::parse) {
        Some(Ok(Current::Pr)) => Some(ItemArg::CurrentPr),
        _ => pr,
    };
    let url = (given.clone()).filter(|input| IssueInput::parse(input) == IssueInput::Url);
    let item = match (pr, url) {
        (Some(item), _) => item.resolve(ctx).await?,
        (None, Some(url)) => match url.parse::<ItemRef>() {
            Ok(pull) if pull.kind() == LinkKind::Pr => pull.into(),
            _ => bail!("shoal review request takes a space or a PR, and {url} is no PR"),
        },
        (None, None) => {
            anyhow::ensure!(
                repository.is_none(),
                "--repo selects the repository of a PR; pass --pr or a URL"
            );
            let space = given.as_deref().map(SpaceSelector::parse).transpose()?;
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
