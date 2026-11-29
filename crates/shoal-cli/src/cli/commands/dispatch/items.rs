use anyhow::{Result, ensure};

use crate::cli::{
    args::items::{ItemsCommand, ViewArgs, WatchArgs},
    commands::{links, review, threads, view},
    context::{CommandContext, Context},
};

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
            if args.items.selects_review() {
                return view_review(&ctx, args).await;
            }
            if args.items.selects_thread() {
                return threads::view(&ctx, args.items.thread_number()?).await;
            }
            view::show(&ctx, args).await
        }
        ItemsCommand::Watch(args) => watch(ctx, args).await,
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
    } = args;
    if items.selects_review() {
        ensure!(
            timeout.is_none(),
            "watch review waits until the review ends; --timeout bounds PR and issue watches"
        );
        ensure!(
            repo.is_none(),
            "--repo names the repository of an item, not a review"
        );
        // An earlier release reruns a review watch unchanged.
        let space = items.space.clone().or(handed_over);
        return review::show::watch(&ctx, items.review_id()?, space).await;
    }
    ensure!(
        handed_over.is_none() || resume,
        "watch takes the space to watch with --space"
    );
    items.space = items.space.or(handed_over);
    links::watch(&ctx, items, repo, timeout, resume).await
}

async fn view_review(ctx: &CommandContext<ViewArgs>, args: ViewArgs) -> Result<i32> {
    ensure!(
        !args.no_comments
            && args.check.is_none()
            && args.job.is_none()
            && !args.web
            && args.repo.name.is_none(),
        "view review takes a review ID and --space only"
    );
    review::show::view(ctx, args.items.review_id()?, args.items.space).await
}
