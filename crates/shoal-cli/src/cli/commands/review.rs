use crate::cli::ui::Acting;
use anyhow::{Result, bail};
use shoal_protocol::entities::Entity;
use shoal_protocol::reach::Question;
use shoal_selectors::Selector;

use crate::{
    cli::{
        args::changes::ReviewCommand,
        context::Context,
        ui::{self, Fallback},
    },
    model::Space,
    reviews::{Review, ReviewId, ReviewTarget},
};
use shoal_protocol::space_names::SpaceSelector;

mod cancel;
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
            let id = match args.review {
                Some(review) => Some(review_id(&ctx, review, None).await?),
                None => None,
            };
            cancel::cancel(&ctx, id, space).await
        }
        ReviewCommand::Vouch(args) => {
            let ctx = ctx.typed(&args);
            let id = review_id(&ctx, args.review, None).await?;
            vouch::vouch(&ctx, id, args.undo).await
        }
    }
}

/// The ID of the workspace's review `review` names, a bare number one of
/// the space `space`, else of the caller's.
pub(super) async fn review_id(
    ctx: &Context,
    review: Selector,
    space: Option<SpaceSelector>,
) -> Result<ReviewId> {
    let resolved = crate::client::spaces::resolve(&ctx.paths, review, space).await?;
    match resolved.entity {
        Entity::Review { id, .. } => Ok(id),
        _ => bail!(
            "{} is a review on the forge, which shoal review does not act on",
            resolved.selector
        ),
    }
}

pub(super) fn acting(command: &ReviewCommand) -> Acting {
    match command {
        ReviewCommand::Request(_) => request::requesting(),
        ReviewCommand::Submit(_)
        | ReviewCommand::Ls(_)
        | ReviewCommand::Cancel(_)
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
    let selected = ui::select_space(ctx, space, Fallback::Picker(&showing())).await?;
    let found = crate::client::spaces::present_space(&ctx.paths, &selected, Question::Read).await?;
    Ok(match found.filter(|space| space.worktree().is_none()) {
        Some(chat) => Reviewed::Chat(Box::new(chat)),
        None => Reviewed::Workspace(selected),
    })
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
