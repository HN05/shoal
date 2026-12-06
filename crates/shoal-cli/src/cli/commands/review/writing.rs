//! `shoal review submit`.
use crate::cli::args::changes::ReviewSubmitArgs;
use crate::cli::args::space_arg::SpaceArg;
use crate::cli::{context::CommandContext, leaf::LeafCommand};
use anyhow::{Result, bail};

use super::super::items::content::read_body;
use crate::cli::args::BodyArgs;
use crate::cli::ui;
use crate::client::reviews;
use crate::{cli::context::Context, reviews::Review};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::SpaceSelector;

impl LeafCommand for ReviewSubmitArgs {
    const PATH: &'static [&'static str] = &["review", "submit"];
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
        "Review {} of {} is submitted: {}.",
        review.id,
        review.workspace,
        review.status()
    );
    ctx.emit(&message, review)?;
    Ok(0)
}

/// The space this runs in when the caller has a pending review of it, which
/// a submit without a space submits before the caller's only one, or when
/// the submit `approves` and the caller has no pending review, which an
/// approval of that space starts.
async fn pending_here(ctx: &Context, approves: bool) -> Result<Option<SpaceSelector>> {
    let Some(SpaceSelector::Id(here)) = ui::space_here(ctx, ui::Workspaces::Below).await? else {
        return Ok(None);
    };
    let pending = reviews::pending().send(&ctx.paths).await?;
    Ok(submits_here(&pending, &here, approves).then_some(SpaceSelector::Id(here)))
}

/// Whether a submit without a space, run in the space `here`, submits a
/// review of it, given the caller's `pending` reviews.
fn submits_here(pending: &[Review], here: &SpaceId, approves: bool) -> bool {
    let reviewed = pending.iter().any(|review| review.workspace_id == *here);
    reviewed || (approves && pending.is_empty())
}

/// The workspace of the caller's only pending review, which a cancel
/// outside every space drops there, on the machine that keeps it; none
/// without one.
pub(super) async fn only_pending(ctx: &Context) -> Result<Option<SpaceSelector>> {
    let pending = reviews::pending().send(&ctx.paths).await?;
    match pending.as_slice() {
        [] => Ok(None),
        [review] => Ok(Some(SpaceSelector::Id(review.workspace_id.clone()))),
        several => bail!(
            "you have pending reviews of {}; name the one to cancel",
            names(several)
        ),
    }
}

fn names(reviews: &[Review]) -> String {
    (reviews.iter())
        .map(|review| format!("{} (review {})", review.workspace, review.id))
        .collect::<Vec<_>>()
        .join(", ")
}

#[cfg(test)]
mod tests;
