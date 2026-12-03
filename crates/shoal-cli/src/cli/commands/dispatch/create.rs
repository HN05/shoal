use anyhow::Result;

use crate::cli::{
    args::create::{ConvertCommand, CreateCommand},
    commands::{contribute, convert, create, start},
    context::Context,
    ui,
};

pub(in crate::cli::commands) async fn run(ctx: Context, command: CreateCommand) -> Result<i32> {
    match command {
        CreateCommand::Start(args) => start::run(&ctx.typed(&*args), *args).await,
        CreateCommand::Contribute(args) => contribute::contribute(&ctx.typed(&args), args).await,
        CreateCommand::Create(args) => create::run(&ctx.typed(&*args), *args).await,
        CreateCommand::Convert { command } => match command {
            ConvertCommand::Workspace(args) => {
                let ctx = ctx.typed(&args);
                let change = args.carrying.change(args.agent);
                let space = ui::maybe_space_of(&ctx, args.space).await?;
                convert::to_workspace(&ctx, space, args.branch, args.mode, change).await
            }
            ConvertCommand::Chat(args) => {
                let ctx = ctx.typed(&args);
                let change = args.carrying.change(args.agent);
                let space = ui::given_space(&ctx, args.space, args.by_item).await?;
                convert::to_chat(&ctx, space, args.mode, change).await
            }
            ConvertCommand::Agent(args) => {
                let ctx = ctx.typed(&args);
                let change = args.carrying.change(Some(args.tool));
                let space = ui::given_space(&ctx, args.space, args.by_item).await?;
                convert::to_agent(&ctx, space, args.mode, change).await
            }
        },
    }
}
