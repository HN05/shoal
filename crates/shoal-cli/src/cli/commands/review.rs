use crate::cli::ui::Acting;
use anyhow::{Result, bail};
use shoal_protocol::reach::Question;
use shoal_selectors::{ReviewItem, Selector};

use crate::{
    cli::{
        args::changes::ReviewCommand,
        context::Context,
        ui::{self, Fallback},
    },
    model::Space,
    reviews::{Review, ReviewTarget},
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

/// The space a review command acts for: a chat, whose linked PRs it
/// reviews, or a workspace.
enum Reviewed {
    Chat(Box<Space>),
    Workspace(SpaceSelector),
}

async fn select(ctx: &Context, space: Option<SpaceSelector>) -> Result<Reviewed> {
    let selected = selected(ctx, space).await?;
    let found = crate::client::spaces::present_space(&ctx.paths, &selected, Question::Read).await?;
    Ok(match found.filter(|space| space.worktree().is_none()) {
        Some(chat) => Reviewed::Chat(Box::new(chat)),
        None => Reviewed::Workspace(selected),
    })
}

/// The space `space` names, else the one this runs in, else one picked.
async fn selected(ctx: &Context, space: Option<SpaceSelector>) -> Result<SpaceSelector> {
    ui::select_space(ctx, space, Fallback::Picker(&showing())).await
}

/// The running chat `space` names, else the chat this runs in when `space`
/// names nothing and the current directory is in no workspace below it.
async fn chat(ctx: &Context, space: Option<&SpaceSelector>) -> Result<Option<Space>> {
    let named = match space {
        Some(space) => space.clone(),
        None if ui::current_chat(ctx, &None).is_some() => {
            ui::select_space(ctx, None, Fallback::OwnSpace).await?
        }
        None => return Ok(None),
    };
    let found = crate::client::spaces::present_space(&ctx.paths, &named, Question::Read).await?;
    Ok(found.filter(|space| space.worktree().is_none()))
}

/// The reviews of a chat's linked PRs run in the workspaces that own their head
/// branches.
async fn chat_reviews(ctx: &Context, chat: &Space) -> Result<Vec<Review>> {
    let repository = chat.repository_id().cloned().map(Into::into);
    let reviews = crate::client::reviews::list(None, repository)
        .send(&ctx.paths)
        .await?;
    Ok(reviews
        .into_iter()
        .filter(|review| match &review.target {
            ReviewTarget::Pr { url, .. } => chat.links.prs.iter().any(|pr| pr.url == *url),
            ReviewTarget::Workspace => false,
        })
        .collect())
}

#[cfg(test)]
mod tests;
