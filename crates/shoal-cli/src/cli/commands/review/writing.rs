use crate::cli::args::changes::ReviewSubmitArgs;
use crate::cli::args::space_arg::SpaceArg;
use crate::cli::{
    context::CommandContext,
    leaf::{Effect, LeafCommand},
};
use anyhow::Result;

use super::super::items::content::read_body;
use crate::cli::args::BodyArgs;
use crate::cli::ui;
use crate::client::reviews;
use crate::{cli::context::Context, reviews::pending};
use shoal_protocol::space_names::SpaceSelector;

impl LeafCommand for ReviewSubmitArgs {
    const PATH: &'static [&'static str] = &["review", "submit"];
    const EFFECT: Effect = Effect::Action;
    type Output = shoal_protocol::reviews::Review;
}

pub(super) async fn submit(
    ctx: &CommandContext<ReviewSubmitArgs>,
    space: Option<SpaceArg>,
    approve: bool,
    body: BodyArgs,
) -> Result<i32> {
    let summary = read_body(body)?.map(|summary| summary.trim_end().to_owned());
    let space = match ui::maybe_space_of(ctx, space).await? {
        Some(space) => Some(space),
        None => pending_here(ctx, approve).await?,
    };
    let review = reviews::submit(space, approve, summary)
        .send(&ctx.paths)
        .await?;
    let message = format!(
        "{} of {} is submitted: {}.",
        review.selector(),
        review.workspace,
        review.status()
    );
    ctx.emit(&message, review)?;
    Ok(0)
}

/// The space this runs in where [`pending::submits_here`] submits its
/// review.
async fn pending_here(ctx: &Context, approves: bool) -> Result<Option<SpaceSelector>> {
    let Some(SpaceSelector::Id(here)) = ui::space_here(ctx).await? else {
        return Ok(None);
    };
    let reviews = reviews::pending().send(&ctx.paths).await?;
    let submits = pending::submits_here(&reviews, &here, approves);
    Ok(submits.then_some(SpaceSelector::Id(here)))
}

pub(super) async fn only_pending(ctx: &Context) -> Result<Option<SpaceSelector>> {
    let reviews = reviews::pending().send(&ctx.paths).await?;
    Ok(pending::only_pending(&reviews)?)
}
