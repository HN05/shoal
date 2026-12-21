use crate::cli::args::changes::ReviewCancelArgs;
use crate::cli::{
    context::CommandContext,
    leaf::{Effect, LeafCommand},
};
use anyhow::Result;

use crate::cli::ui;
use crate::client::reviews;

use super::Numbered;
use shoal_protocol::space_names::SpaceSelector;

/// Cancel `review`, else the caller's pending review of the space named
/// or this runs in, or its queued or running one, a chat's that of one of
/// its linked PRs; in the space this runs in with nothing to cancel, or
/// outside every space, the caller's only pending review.
impl LeafCommand for ReviewCancelArgs {
    const PATH: &'static [&'static str] = &["review", "cancel"];
    const EFFECT: Effect = Effect::Action;
    type Output = shoal_protocol::reviews::Review;
}

pub(super) async fn cancel(
    ctx: &CommandContext<ReviewCancelArgs>,
    review: Option<Numbered>,
    space: Option<SpaceSelector>,
) -> Result<i32> {
    let cancelling = match (review, space) {
        (Some(review), _) => reviews::cancel(Some(review.workspace), Some(review.number)),
        (None, Some(space)) => reviews::cancel(Some(space), None),
        (None, None) => match ui::space_here(ctx).await? {
            Some(here) => reviews::cancel_here(here),
            None => match super::writing::only_pending(ctx).await? {
                Some(workspace) => reviews::cancel(Some(workspace), None),
                None => reviews::cancel(Some(super::selected(ctx, None).await?), None),
            },
        },
    };
    let review = cancelling.send(&ctx.paths).await?;
    ctx.emit(&format!("{} cancelled.", review.selector()), review)?;
    Ok(0)
}
