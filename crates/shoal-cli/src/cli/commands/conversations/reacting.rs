use anyhow::{Context as _, Result, bail, ensure};
use shoal_protocol::threads::{ReactionName, ThreadNumber};

use super::{item_selector, named};
use crate::cli::{
    args::{
        conversations::{ConversationArg, ReactArgs},
        items::NamedItem,
        space_arg::SpaceArg,
    },
    context::Context,
    leaf::{Effect, LeafCommand},
};
use crate::client::output::conversations::Conversed;
use crate::forge::items::{action::Action, reaction::ReactionChange};

impl LeafCommand for ReactArgs {
    const PATH: &'static [&'static str] = &["react"];
    const EFFECT: Effect = Effect::Action;
    type Output = Conversed;
}

/// Add or remove the caller's reaction on a thread's post, or on an
/// issue's or PR's comment or description.
pub(in crate::cli::commands) async fn react(ctx: Context, args: ReactArgs) -> Result<i32> {
    let ctx = ctx.typed(&args);
    let ReactArgs {
        post,
        reaction,
        remove,
        space,
    } = args;
    let verb = if remove { "Removed" } else { "Added" };
    match reacted(post, space, &reaction)? {
        Reacted::ThreadPost {
            thread,
            post,
            reaction,
        } => crate::cli::commands::threads::react(&ctx, thread, post, reaction, remove).await,
        Reacted::ItemPost { item, space, post } => {
            let kind = (item.kind.item()).context("only an issue or PR takes reactions")?;
            let outcome = format!("{verb} {reaction} on {}/post{post}", named(&item));
            let change = ReactionChange {
                post,
                content: reaction,
                remove,
            };
            let selector = item_selector(&ctx, &item, space).await?;
            let action = Action::React(change);
            crate::cli::commands::items::act(&ctx, selector, kind, action, &outcome).await
        }
    }
}

/// The post `shoal react` reacts to.
#[derive(Debug)]
enum Reacted {
    ThreadPost {
        thread: ThreadNumber,
        post: u32,
        reaction: ReactionName,
    },
    ItemPost {
        item: NamedItem,
        space: Option<SpaceArg>,
        post: u32,
    },
}

/// The post that `shoal react` reacts to with `reaction`, where an issue
/// or PR names its description, post 1. A whole thread, a reaction no
/// Shoal thread takes, and a space beside a thread's post are refused.
fn reacted(post: ConversationArg, space: Option<SpaceArg>, reaction: &str) -> Result<Reacted> {
    match post {
        ConversationArg::ThreadPost { thread, post } => {
            ensure!(
                space.is_none(),
                "a thread's selector names its space, such as s3/t2/post{post}"
            );
            Ok(Reacted::ThreadPost {
                thread,
                post,
                reaction: reaction.parse()?,
            })
        }
        ConversationArg::Item(item) => Ok(Reacted::ItemPost {
            item,
            space,
            post: 1,
        }),
        ConversationArg::ItemPost { item, post } => Ok(Reacted::ItemPost { item, space, post }),
        ConversationArg::Thread(thread) => {
            bail!("name the post of {thread} to react to, such as {thread}/post2")
        }
    }
}

#[cfg(test)]
mod tests;
