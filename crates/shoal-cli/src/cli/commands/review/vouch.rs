//! `shoal review vouch`.
use crate::cli::args::changes::ReviewVouchArgs;
use crate::cli::{context::CommandContext, leaf::LeafCommand};
use anyhow::Result;

use crate::client::reviews;
use crate::reviews::ReviewId;

/// Vouch for review `id` over the influences on its reviewer so far, or
/// withdraw that vouch when `undo`.
impl LeafCommand for ReviewVouchArgs {
    const PATH: &'static [&'static str] = &["review", "vouch"];
    type Output = shoal_protocol::reviews::Review;
}

pub(super) async fn vouch(
    ctx: &CommandContext<ReviewVouchArgs>,
    id: ReviewId,
    undo: bool,
) -> Result<i32> {
    let review = reviews::vouch(id, undo).send(&ctx.paths).await?;
    let done = match undo {
        true => "vouch withdrawn",
        false => "vouched for",
    };
    ctx.emit(&format!("Review {}: {done}.", review.id), review)?;
    Ok(0)
}
