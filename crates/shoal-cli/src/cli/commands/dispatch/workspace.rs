use anyhow::Result;

use crate::cli::{
    args::workspace::WorkspaceCommand,
    commands::{adopt, cd, edit, refresh, restore, setup},
    context::Context,
};

pub(in crate::cli::commands) async fn run(ctx: Context, command: WorkspaceCommand) -> Result<i32> {
    match command {
        WorkspaceCommand::Cd(args) => cd::cd(&ctx.typed(&args), args.workspace).await,
        WorkspaceCommand::Edit(args) => edit::edit(&ctx, args.workspace, args.args).await,
        WorkspaceCommand::Adopt(args) => {
            let ctx = ctx.typed(&args);
            adopt::adopt(&ctx, args.path, args.repository, args.copy).await
        }
        WorkspaceCommand::Setup(args) => {
            let ctx = ctx.typed(&args);
            match args.skip {
                false => setup::setup(&ctx, args.workspace).await,
                true => setup::skip_setup(&ctx, args.workspace).await,
            }
        }
        WorkspaceCommand::Refresh(args) => {
            refresh::refresh(&ctx.typed(&args), args.workspace).await
        }
        WorkspaceCommand::Checkpoint(args) => {
            restore::checkpoint(&ctx.typed(&args), args.workspace, args.name).await
        }
    }
}
