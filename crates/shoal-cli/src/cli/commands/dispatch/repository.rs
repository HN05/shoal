use anyhow::Result;

use crate::cli::{
    args::repository::{ForgeCommand, LabelCommand, RepositoryCommand},
    commands::{api, capabilities, download, labels, reactions, repositories},
    context::Context,
};

pub(in crate::cli::commands) async fn run(ctx: Context, command: RepositoryCommand) -> Result<i32> {
    match command {
        RepositoryCommand::Forge { command } => match command {
            ForgeCommand::Capabilities(args) => {
                capabilities::capabilities(&ctx.typed(&args), args.repository).await
            }
            ForgeCommand::Reactions(args) => {
                reactions::reactions(&ctx.typed(&args), args.repository).await
            }
            ForgeCommand::Api(args) => api::api(&ctx.typed(&args), args).await,
            ForgeCommand::Download(args) => download::download(&ctx.typed(&args), args).await,
        },
        RepositoryCommand::Label { command } => match command {
            LabelCommand::Ls(args) => labels::list(&ctx.typed(&args), args.repository).await,
            LabelCommand::Create(args) => labels::create(&ctx.typed(&args), args).await,
            LabelCommand::Edit(args) => labels::edit(&ctx.typed(&args), args).await,
            LabelCommand::Delete(args) => labels::delete(&ctx.typed(&args), args).await,
        },
        RepositoryCommand::Repo {
            command: Some(command),
            ..
        } => repositories::run(ctx, command).await,
        RepositoryCommand::Repo { command: None, .. } => {
            unreachable!("the repository menu returns a command")
        }
    }
}
