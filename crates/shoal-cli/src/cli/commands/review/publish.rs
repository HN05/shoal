use crate::cli::args::changes::ReviewPublishArgs;
use crate::cli::{
    context::CommandContext,
    leaf::{Effect, LeafCommand},
};
use anyhow::Result;

use crate::client::reviews;
use crate::reviews::{Publication, Review};
use shoal_protocol::space_names::SpaceSelector;

use super::Numbered;

/// Publish `review`, else the newest review of the space named or this
/// runs in, a chat's that of its linked PRs, with the rest of its series.
impl LeafCommand for ReviewPublishArgs {
    const PATH: &'static [&'static str] = &["review", "publish"];
    const EFFECT: Effect = Effect::Action;
    type Output = Vec<Review>;
}

pub(super) async fn publish(
    ctx: &CommandContext<ReviewPublishArgs>,
    review: Option<Numbered>,
    space: Option<SpaceSelector>,
    sync: bool,
) -> Result<i32> {
    let publishing = match review {
        Some(review) => reviews::publish(review.workspace, Some(review.number), sync),
        None => reviews::publish(super::selected(ctx, space).await?, None, sync),
    };
    let published = publishing.send(&ctx.paths).await?;
    let lines: Vec<String> = published.iter().map(published_line).collect();
    ctx.emit(&lines.join("\n"), published)?;
    Ok(0)
}

/// What publishing `review` did, as one line.
fn published_line(review: &Review) -> String {
    match &review.published {
        Some(Publication::Published { url }) => {
            format!("{} published to {url}.", review.selector())
        }
        _ => format!("{} published.", review.selector()),
    }
}
