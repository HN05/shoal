use anyhow::{Result, ensure};
use shoal_protocol::model::{DirectoryTarget, WorktreeSelector};

use crate::cli::{
    args::workspace::{CdTarget, WorkspaceCommand, WorktreeCommand, WorktreeOrSpace},
    commands::{
        cd, edit, home, refresh, restore, setup, worktree_access, worktree_add, worktree_rm,
    },
    context::Context,
    recent, ui,
};

pub(in crate::cli::commands) async fn run(ctx: Context, command: WorkspaceCommand) -> Result<i32> {
    match command {
        WorkspaceCommand::Cd(args) => {
            let ctx = ctx.typed(&args);
            let directory = |to| cd::change_directory(&ctx, to, &args.by_item);
            let space = match args.workspace {
                Some(CdTarget::Space(space)) => Some(space),
                None => None,
                // A shell follows its own history; a process without one,
                // such as an agent's, returns to where its space worked before.
                Some(CdTarget::Previous) if shoal_workers::history::keeps_history(&ctx.paths) => {
                    let worktree = WorktreeSelector::Id(recent::previous_worktree(&ctx).await?);
                    return directory(DirectoryTarget::Worktree(worktree)).await;
                }
                Some(CdTarget::Previous) => return directory(DirectoryTarget::Previous).await,
                Some(CdTarget::Worktree(worktree)) => {
                    return directory(DirectoryTarget::Worktree(worktree)).await;
                }
                Some(CdTarget::Checkout(repository)) => {
                    return directory(DirectoryTarget::Checkout(repository.map(Into::into))).await;
                }
            };
            let workspace = ui::given_space(&ctx, space, args.by_item).await?;
            cd::cd(&ctx, workspace).await
        }
        WorkspaceCommand::Home(args) => {
            let workspace = ui::given_space(&ctx, args.workspace, args.by_item).await?;
            home::home(&ctx, workspace, home::opening(args.window, args.split)).await
        }
        WorkspaceCommand::Edit(args) => {
            let space = match args.workspace {
                Some(WorktreeOrSpace::Worktree(worktree)) => {
                    args.by_item
                        .ensure_unused(&format!("worktree {worktree}"))?;
                    return edit::edit_entered(&ctx, worktree, args.args).await;
                }
                Some(WorktreeOrSpace::Space(space)) => Some(space),
                None => None,
            };
            let workspace = ui::given_space(&ctx, space, args.by_item).await?;
            edit::edit(&ctx, workspace, args.args).await
        }
        WorkspaceCommand::Setup(args) => {
            let ctx = ctx.typed(&args);
            let space = match args.workspace {
                Some(WorktreeOrSpace::Worktree(worktree)) => {
                    ensure!(!args.skip, "--skip takes a space, not worktree {worktree}");
                    args.by_item
                        .ensure_unused(&format!("worktree {worktree}"))?;
                    return setup::setup_worktree(&ctx, worktree, args.machine).await;
                }
                Some(WorktreeOrSpace::Space(space)) => Some(space),
                None => None,
            };
            ensure!(
                args.machine.is_none(),
                "--machine names the machine to set up a worktree on, as w12; a space's setup runs on its own machine"
            );
            let workspace = ui::given_space(&ctx, space, args.by_item).await?;
            match args.skip {
                false => setup::setup(&ctx, workspace).await,
                true => setup::skip_setup(&ctx, workspace).await,
            }
        }
        WorkspaceCommand::Refresh(args) => {
            let ctx = ctx.typed(&args);
            let workspace = ui::given_space(&ctx, args.workspace, args.by_item).await?;
            refresh::refresh(&ctx, workspace).await
        }
        WorkspaceCommand::Checkpoint(args) => {
            if let Some(name) = &args.name {
                shoal_core::worktree_names::check_checkpoint_name(name)?;
            }
            let ctx = ctx.typed(&args);
            let workspace = ui::given_space(&ctx, args.workspace, args.by_item).await?;
            restore::checkpoint(&ctx, workspace, args.name).await
        }
        WorkspaceCommand::Worktree { command } => match command {
            WorktreeCommand::Add(args) => {
                let ctx = ctx.typed(&*args);
                worktree_add::add(&ctx, *args).await
            }
            WorktreeCommand::Rm(args) => {
                let ctx = ctx.typed(&args);
                worktree_rm::rm(&ctx, args.worktree).await
            }
            WorktreeCommand::Read(args) => {
                let ctx = ctx.typed(&args);
                worktree_access::set(&ctx, args.into()).await
            }
            WorktreeCommand::Write(args) => {
                let ctx = ctx.typed(&args);
                worktree_access::set(&ctx, args.into()).await
            }
            WorktreeCommand::Release(args) => {
                let ctx = ctx.typed(&args);
                worktree_access::release(&ctx, args).await
            }
            WorktreeCommand::Ls(args) => worktree_access::list(&ctx.typed(&args)).await,
        },
    }
}
