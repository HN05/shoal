use crate::cli::args::changes::ReviewVouchArgs;
use crate::cli::{
    context::CommandContext,
    leaf::{Effect, LeafCommand},
};
use anyhow::Result;

use crate::client::reviews;
use crate::reviews::ReviewId;

impl LeafCommand for ReviewVouchArgs {
    const PATH: &'static [&'static str] = &["review", "vouch"];
    const EFFECT: Effect = Effect::Action;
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
    ctx.emit(&format!("{}: {done}.", review.selector()), review)?;
    Ok(0)
}
