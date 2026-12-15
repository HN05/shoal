use crate::cli::args::changes::ReviewCancelArgs;
use crate::cli::{
    context::CommandContext,
    leaf::{Effect, LeafCommand},
};
use anyhow::{Context as _, Result};

use crate::client::reviews::{self, PreparedReview};
use crate::{
    cli::{context::Context, ui},
    model::Space,
    reviews::Review,
};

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
        (None, Some(space)) => cancelled(ctx, Some(space), false).await?,
        (None, None) => match ui::space_here(ctx).await? {
            Some(here) => cancelled(ctx, Some(here), true).await?,
            None => match super::writing::only_pending(ctx).await? {
                Some(workspace) => reviews::cancel(Some(workspace), None),
                None => cancelled(ctx, None, false).await?,
            },
        },
    };
    let review = cancelling.send(&ctx.paths).await?;
    ctx.emit(&format!("{} cancelled.", review.selector()), review)?;
    Ok(0)
}

/// What a cancellation without an ID sends for the space `space` names,
/// else one picked: for a workspace, its pending, queued or running review,
/// which the daemon finds, and for a chat, the queued or running review of
/// its linked PRs; `here` when it is the space this runs in, where with
/// nothing to cancel the caller's only pending review goes.
async fn cancelled(
    ctx: &Context,
    space: Option<SpaceSelector>,
    here: bool,
) -> Result<PreparedReview<Review>> {
    Ok(match (super::select(ctx, space).await?, here) {
        (super::Reviewed::Chat(chat), here) => chat_cancelled(ctx, &chat, here).await?,
        (super::Reviewed::Workspace(workspace), true) => reviews::cancel_here(workspace),
        (super::Reviewed::Workspace(workspace), false) => reviews::cancel(Some(workspace), None),
    })
}

async fn chat_cancelled(ctx: &Context, chat: &Space, here: bool) -> Result<PreparedReview<Review>> {
    if let Some(review) = active_review(ctx, chat).await? {
        return Ok(reviews::cancel(Some(review.workspace), Some(review.number)));
    }
    let pending = match here {
        true => super::writing::only_pending(ctx).await?,
        false => None,
    };
    let workspace = pending
        .with_context(|| format!("no review of {}'s PRs is queued or running", chat.name))?;
    Ok(reviews::cancel(Some(workspace), None))
}

async fn active_review(ctx: &Context, chat: &Space) -> Result<Option<Numbered>> {
    let reviews = super::chat_reviews(ctx, chat).await?;
    let active = (reviews.into_iter()).find(|review| review.state.is_active());
    Ok(active.map(|review| Numbered {
        workspace: SpaceSelector::id(&review.workspace_id),
        number: review.number,
    }))
}
