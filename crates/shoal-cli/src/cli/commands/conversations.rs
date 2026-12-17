use anyhow::{Result, bail, ensure};

use crate::{
    cli::{
        args::{
            ItemArg,
            changes::{ItemSelector, TargetRepo},
            space_arg::SpaceArg,
            conversations::{ConversationArg, ResolveArgs},
            items::NamedItem,
        },
        context::Context,
        leaf::{Effect, LeafCommand},
    },
    client::output::conversations::Conversed,
    forge::items::link::LinkKind,
};

impl LeafCommand for ResolveArgs {
    const PATH: &'static [&'static str] = &["resolve"];
    const EFFECT: Effect = Effect::Action;
    type Output = Conversed;
}

/// Settle a Shoal thread with an outcome, or resolve a PR's review
/// thread; an issue or PR itself is closed instead.
pub(super) async fn resolve(ctx: Context, args: ResolveArgs) -> Result<i32> {
    let ctx = ctx.typed(&args);
    let ResolveArgs {
        conversation,
        space,
        outcome,
        data,
        undo,
        confirmation,
    } = args;
    match conversation {
        ConversationArg::Thread(number) => {
            ensure!(
                space.is_none(),
                "a thread's selector names its space, such as s3/t2"
            );
            let resolving = super::threads::resolving(outcome, data, undo)?;
            super::threads::resolve(&ctx, number, resolving).await
        }
        ConversationArg::ItemPost { item, post } if item.kind == LinkKind::Pr => {
            ensure!(
                outcome.is_none() && data.of.is_none() && data.reason.is_none() && data.issue.is_none(),
                "an outcome settles a Shoal thread; a review thread resolves without one"
            );
            let selector = item_selector(&ctx, &item, space).await?;
            super::items::thread::resolve(&ctx, selector, post, !undo, confirmation.yes).await
        }
        ConversationArg::ItemPost { item, post } => bail!(
            "{}/post{post} is an issue's comment, which no thread holds; resolve a thread or a PR's review comment",
            named(&item)
        ),
        ConversationArg::ThreadPost { thread, .. } => {
            bail!("a thread resolves as a whole: shoal resolve {thread} <outcome>")
        }
        ConversationArg::Item(item) => bail!(
            "{} has no thread to resolve; close it with shoal {} close",
            named(&item),
            item.kind
        ),
    }
}

/// The item `item` names, for the commands that act on issues and PRs.
async fn item_selector(
    ctx: &Context,
    item: &NamedItem,
    space: Option<SpaceArg>,
) -> Result<ItemSelector> {
    Ok(ItemSelector {
        item: Some(ItemArg::Named(super::links::item_input(ctx, item).await?)),
        space,
        repo: TargetRepo::default(),
    })
}

fn named(item: &NamedItem) -> String {
    item.selector()
        .map_or_else(|| item.input.to_string(), |selector| selector.to_string())
}
