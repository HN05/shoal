//! `shoal review request`.
use anyhow::{Result, bail};

use crate::cli::args::changes::ReviewRequestArgs;
use crate::cli::ui::{self, Acting, Fallback};
use crate::cli::{context::CommandContext, leaf::LeafCommand};
use crate::client::reviews;
use crate::forge::{
    IssueInput,
    items::{
        link::{ItemKind, LinkKind},
        reference::{ItemInput, ItemRef},
    },
};
use crate::reviews::{RequestTarget, Review, ReviewRequest};
use shoal_protocol::space_names::SpaceSelector;

impl LeafCommand for ReviewRequestArgs {
    const PATH: &'static [&'static str] = &["review", "request"];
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
    };
    let review = reviews::request_review(request).send(&ctx.paths).await?;
    ctx.emit(&requested(&review), review)?;
    Ok(0)
}

/// What a request prints of the review it asked for.
fn requested(review: &Review) -> String {
    let head = review.head.as_ref().map_or("", |head| head.short());
    format!(
        "Review {} of {} at {head}: {} by {}. Its findings arrive as a message.",
        review.id,
        review.workspace,
        review.status(),
        review.author.label()
    )
}

/// How the command acts on a space a picker offers.
pub(super) fn requesting() -> Acting {
    Acting::request(|space| reviews::request_review(space_request(space)))
}

/// A request of a review of the work of `space`.
fn space_request(space: SpaceSelector) -> ReviewRequest {
    ReviewRequest {
        target: RequestTarget::Space { space },
        agent: None,
        model: Default::default(),
        fresh: false,
    }
}

/// What the arguments ask to review: the PR `--pr` or a URL names, read
/// in the repository `--repo` names or the URL's, else a space.
async fn target(
    ctx: &CommandContext<ReviewRequestArgs>,
    given: Option<String>,
    pr: Option<ItemInput>,
    repository: Option<String>,
) -> Result<RequestTarget> {
    let url = (given.clone()).filter(|input| IssueInput::parse(input) == IssueInput::Url);
    let item = match (pr, url) {
        (Some(item), _) => item,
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
            let fallback = Fallback::CurrentDirectory(&requesting);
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
