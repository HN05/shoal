use crate::cli::args::changes::ReviewPublishArgs;
use crate::cli::{
    context::CommandContext,
    leaf::{Effect, LeafCommand},
};
use anyhow::{Context as _, Result};

use crate::client::reviews;
use crate::reviews::{Publication, Review};
use shoal_protocol::space_names::SpaceSelector;

use super::{Numbered, Reviewed};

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
) -> Result<i32> {
    let publishing = match review {
        Some(review) => reviews::publish(review.workspace, Some(review.number)),
        None => match super::select(ctx, space).await? {
            Reviewed::Workspace(workspace) => reviews::publish(workspace, None),
            Reviewed::Chat(chat) => {
                let newest = (super::chat_reviews(ctx, &chat).await?.into_iter().next())
                    .with_context(|| format!("{} has no reviews to publish", chat.name))?;
                reviews::publish(SpaceSelector::id(&newest.workspace_id), Some(newest.number))
            }
        },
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
