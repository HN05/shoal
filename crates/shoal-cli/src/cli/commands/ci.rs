mod act;
mod read;

use anyhow::Result;

pub(super) use self::read::{job_log, open_run, render_run};
use crate::{
    cli::{
        args::ci::CiCommand,
        commands::items::{current_context, select_item_target},
        context::Context,
        ui,
    },
    forge::ci::{CiAction, run_view::RunFilter},
    protocol::RepoTarget,
};
use shoal_protocol::space_names::SpaceSelector;

pub(super) async fn run(ctx: Context, command: CiCommand) -> Result<i32> {
    match command {
        CiCommand::Ls(args) => {
            let ctx = ctx.typed(&args);
            let filter = RunFilter {
                branch: args.branch,
                workflow: args.workflow,
                commit: None,
                limit: args.limit,
            };
            read::list(&ctx, args.space, args.repo.name, args.pr, filter).await
        }
        CiCommand::Run(args) => act::start(&ctx.typed(&args), args).await,
        CiCommand::Rerun(args) => {
            let ctx = ctx.typed(&args);
            act::act(&ctx, args.target, CiAction::Rerun, args.failed).await
        }
        CiCommand::Cancel(args) => {
            act::act(&ctx.typed(&args), args.target, CiAction::Cancel, false).await
        }
        CiCommand::Approve(args) => act::approve(&ctx.typed(&args), args.subject).await,
    }
}

/// A workflow named by its URL names its repository and needs no context.
async fn workflow_target(
    ctx: &Context,
    space: Option<SpaceSelector>,
    repo: Option<String>,
    url: bool,
    starting: &crate::cli::ui::Acting,
) -> Result<RepoTarget> {
    if space.is_none()
        && repo.is_none()
        && url
        && ui::current_without_worktree(ctx, &space).is_none()
    {
        let context = current_context(ctx).await?;
        return Ok(RepoTarget {
            context,
            repository: None,
        });
    }
    select_item_target(ctx, space, repo, None, starting).await
}
