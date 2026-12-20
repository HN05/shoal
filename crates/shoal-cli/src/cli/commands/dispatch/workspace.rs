use anyhow::Result;

use crate::cli::{
    args::workspace::{WorkspaceCommand, WorktreeCommand},
    commands::{adopt, cd, edit, home, refresh, restore, setup, worktree_rm},
    context::Context,
    ui,
};

pub(in crate::cli::commands) async fn run(ctx: Context, command: WorkspaceCommand) -> Result<i32> {
    match command {
        WorkspaceCommand::Cd(args) => {
            let ctx = ctx.typed(&args);
            let workspace = ui::given_space(&ctx, args.workspace, args.by_item).await?;
            cd::cd(&ctx, workspace).await
        }
        WorkspaceCommand::Home(args) => {
            let workspace = ui::given_space(&ctx, args.workspace, args.by_item).await?;
            home::home(&ctx, workspace, home::opening(args.window, args.split)).await
        }
        WorkspaceCommand::Edit(args) => {
            let workspace = ui::given_space(&ctx, args.workspace, args.by_item).await?;
            edit::edit(&ctx, workspace, args.args).await
        }
        WorkspaceCommand::Adopt(args) => {
            let ctx = ctx.typed(&args);
            adopt::adopt(&ctx, args.path, args.repository, args.copy).await
        }
        WorkspaceCommand::Setup(args) => {
            let ctx = ctx.typed(&args);
            let workspace = ui::given_space(&ctx, args.workspace, args.by_item).await?;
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
            WorktreeCommand::Rm(args) => {
                let ctx = ctx.typed(&args);
                worktree_rm::rm(&ctx, args.worktree).await
            }
        },
    }
}
