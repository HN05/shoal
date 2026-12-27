use anyhow::{Result, ensure};

use crate::cli::{
    args::{
        items::{ItemWord, ItemsCommand, ViewArgs, WatchArgs},
        space_arg::SpaceArg,
    },
    commands::{links, review, threads, view, watches},
    context::{CommandContext, Context},
    ui,
};
use shoal_protocol::space_names::SpaceSelector;
use shoal_selectors::Selector;

pub(in crate::cli::commands) async fn run(ctx: Context, command: ItemsCommand) -> Result<i32> {
    match command {
        ItemsCommand::Link(args) => {
            let ctx = ctx.typed(&args);
            match threads::selects_thread(&args.items) {
                true => threads::link(&ctx, args.items, true).await,
                false => links::link(&ctx, args.items, args.yes).await,
            }
        }
        ItemsCommand::Unlink(args) => {
            let ctx = ctx.typed(&args);
            match threads::selects_thread(&args.items) {
                true => threads::link(&ctx, args.items, false).await,
                false => links::unlink(&ctx, args.items).await,
            }
        }
        ItemsCommand::View(args) => {
            let ctx = ctx.typed(&args);
            if args.schema || args.paths_flag().is_some() {
                return view::show(&ctx, args).await;
            }
            if let Some(review) = args.items.review() {
                return view_review(&ctx, args, review).await;
            }
            if let Some(number) = args.items.thread() {
                return threads::view(&ctx, number).await;
            }
            view::show(&ctx, args).await
        }
        ItemsCommand::Watch(args) => watch(ctx, args).await,
        ItemsCommand::Unwatch(args) => {
            let ctx = ctx.typed(&args);
            watches::end(&ctx, args.items, args.more).await
        }
        ItemsCommand::Ready(args) => {
            let ctx = ctx.typed(&args);
            if args.undo {
                let draft = (args.draft || args.no_draft).then_some(args.draft);
                return links::unready(&ctx, args.items, draft).await;
            }
            links::ready(&ctx, args.items).await
        }
    }
}

async fn watch(ctx: Context, args: WatchArgs) -> Result<i32> {
    let ctx = ctx.typed(&args);
    let WatchArgs {
        mut items,
        repo,
        timeout,
        handed_over,
        resume,
        save,
        on,
        more,
    } = args;
    if save {
        return watches::save(&ctx, items, more, on).await;
    }
    if let Some(review) = items.review() {
        ensure!(
            timeout.is_none(),
            "watch review waits until the review ends; --timeout bounds PR and issue watches"
        );
        ensure!(
            repo.is_none(),
            "--repo names the repository of an item, not a review"
        );
        // An earlier release reruns a review watch unchanged.
        let space = items.space.clone().or(handed_over.map(SpaceArg::from));
        let space = ui::maybe_space_of(&ctx, space).await?;
        let (id, space) = named_review(&ctx, review, space).await?;
        return review::show::watch(&ctx, id, space).await;
    }
    ensure!(
        handed_over.is_none() || resume,
        "watch takes the space to watch with --space"
    );
    ensure!(
        !matches!(items.item, Some(ItemWord::Paths(_))),
        "watch waits for issues, PRs, CI runs and local reviews; --save saves a watch of any path"
    );
    items.space = items.space.or(handed_over.map(SpaceArg::from));
    links::watch(&ctx, items, repo, timeout, resume).await
}

async fn view_review(
    ctx: &CommandContext<ViewArgs>,
    args: ViewArgs,
    review: Option<Selector>,
) -> Result<i32> {
    ensure!(
        !args.no_comments
            && args.check.is_none()
            && args.job.is_none()
            && !args.web
            && args.repo.name.is_none(),
        "view review takes a review and --space only"
    );
    let space = ui::maybe_space_of(ctx, args.items.space.clone()).await?;
    let (id, space) = named_review(ctx, review, space).await?;
    review::show::view(ctx, id, space).await
}

/// The review `review` names, a bare number one of the space `space`,
/// with the space whose latest review shows without one.
async fn named_review(
    ctx: &Context,
    review: Option<Selector>,
    space: Option<SpaceSelector>,
) -> Result<(Option<review::Numbered>, Option<SpaceSelector>)> {
    Ok(match review {
        Some(review) => (Some(review::numbered(ctx, review, space).await?), None),
        None => (None, space),
    })
}
