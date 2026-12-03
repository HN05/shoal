//! `shoal review`.
use crate::cli::args::changes::ReviewRunArgs;
use crate::cli::ui::Acting;
use anyhow::Result;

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
pub(super) mod show;
mod start;
mod writing;

pub(super) async fn run(ctx: Context, command: ReviewCommand) -> Result<i32> {
    match command {
        ReviewCommand::Run(args) => {
            let ctx = ctx.typed(&args);
            let post = (args.post || args.no_post).then_some(args.post);
            let target = start::Target::new(args.space, args.pr, args.repository, post)?;
            let model = args.model.into();
            let reviewer = start::Reviewer::new(args.manual, args.agent, &model);
            start::start(&ctx, target, reviewer, model, args.args).await
        }
        ReviewCommand::Start(args) => {
            let ctx = ctx.typed(&args);
            let space = ui::given_space(&ctx, args.space, args.by_item).await?;
            writing::start(&ctx, space).await
        }
        ReviewCommand::Submit(args) => {
            let ctx = ctx.typed(&args);
            let space = ui::given_space(&ctx, args.space, args.by_item).await?;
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
            cancel::cancel(&ctx, args.id, space).await
        }
    }
}

pub(super) fn acting(command: &ReviewCommand) -> Acting {
    match command {
        ReviewCommand::Run(ReviewRunArgs {
            manual,
            agent,
            model,
            ..
        }) => start::reviewing(&start::Reviewer::new(
            *manual,
            agent.clone(),
            &model.clone().into(),
        )),
        ReviewCommand::Start(_) => writing::starting(),
        ReviewCommand::Submit(_) | ReviewCommand::Ls(_) | ReviewCommand::Cancel(_) => showing(),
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
    let selected = ui::select_space(ctx, space, Fallback::CurrentDirectory(&showing())).await?;
    let found = crate::client::spaces::present_space(&ctx.paths, &selected).await?;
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
            ui::select_space(ctx, None, Fallback::CurrentDirectoryOnly).await?
        }
        None => return Ok(None),
    };
    let found = crate::client::spaces::present_space(&ctx.paths, &named).await?;
    Ok(found.filter(|space| space.worktree().is_none()))
}

/// The reviews of a chat's linked PRs run in the workspaces that own their head
/// branches.
async fn chat_reviews(ctx: &Context, chat: &Space) -> Result<Vec<Review>> {
    let repository = chat.repository_id.clone().map(Into::into);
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
