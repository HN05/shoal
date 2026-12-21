use crate::cli::ui::Acting;
use anyhow::{Result, bail};
use shoal_selectors::{ReviewItem, Selector};

use crate::cli::{
    args::changes::ReviewCommand,
    context::Context,
    ui::{self, Fallback},
};
use shoal_protocol::space_names::SpaceSelector;

mod cancel;
mod publish;
mod request;
pub(super) mod show;
mod vouch;
mod writing;

pub(super) async fn run(ctx: Context, command: ReviewCommand) -> Result<i32> {
    match command {
        ReviewCommand::Request(args) => {
            let ctx = ctx.typed(&args);
            request::request(&ctx, args).await
        }
        ReviewCommand::Submit(args) => {
            let ctx = ctx.typed(&args);
            let space = args.by_item.or(args.space)?;
            writing::submit(&ctx, space, args.approve, args.body).await
        }
        ReviewCommand::Ls(args) => {
            let ctx = ctx.typed(&args);
            let space = ui::given_space(&ctx, args.space, args.by_item).await?;
            show::list(&ctx, space, args.repository).await
        }
        ReviewCommand::Cancel(args) => {
            let ctx = ctx.typed(&args);
            let space = ui::given_space(&ctx, args.space, args.by_item).await?;
            let review = match args.review {
                Some(review) => Some(numbered(&ctx, review, None).await?),
                None => None,
            };
            cancel::cancel(&ctx, review, space).await
        }
        ReviewCommand::Publish(args) => {
            let ctx = ctx.typed(&args);
            let space = ui::given_space(&ctx, args.space, args.by_item).await?;
            let review = match args.review {
                Some(review) => Some(numbered(&ctx, review, None).await?),
                None => None,
            };
            publish::publish(&ctx, review, space, !args.no_sync).await
        }
        ReviewCommand::Vouch(args) => {
            let ctx = ctx.typed(&args);
            let review = numbered(&ctx, args.review, None).await?;
            vouch::vouch(&ctx, review, args.undo).await
        }
    }
}

/// A workspace's review by its number there, which the workspace's
/// machine resolves.
pub(super) struct Numbered {
    pub(super) workspace: SpaceSelector,
    pub(super) number: u32,
}

/// The review `review` names; a bare number is one of the space `space`
/// names, else of the chat or workspace this runs in, else of one picked.
pub(super) async fn numbered(
    ctx: &Context,
    review: Selector,
    space: Option<SpaceSelector>,
) -> Result<Numbered> {
    let Selector::Review(ReviewItem {
        reviewed: shoal_selectors::Reviewed::Space(workspace),
        number,
    }) = review
    else {
        bail!("{review} is a review on the forge, which shoal review does not act on");
    };
    let named = workspace.map(SpaceSelector::Number).or(space);
    let workspace = ui::select_space(ctx, named, Fallback::Picker(&showing())).await?;
    Ok(Numbered { workspace, number })
}

pub(super) fn acting(command: &ReviewCommand) -> Acting {
    match command {
        ReviewCommand::Request(_) => request::requesting(),
        ReviewCommand::Submit(_)
        | ReviewCommand::Ls(_)
        | ReviewCommand::Cancel(_)
        | ReviewCommand::Publish(_)
        | ReviewCommand::Vouch(_) => showing(),
    }
}

fn showing() -> Acting {
    Acting::request(|space| crate::client::reviews::show(Some(space), None))
}

/// The space `space` names, else the one this runs in, else one picked.
async fn selected(ctx: &Context, space: Option<SpaceSelector>) -> Result<SpaceSelector> {
    ui::select_space(ctx, space, Fallback::Picker(&showing())).await
}

#[cfg(test)]
mod tests;
