use anyhow::Result;

use crate::cli::{
    args::create::CreateCommand,
    commands::{contribute, convert, start},
    context::Context,
    ui,
};

pub(in crate::cli::commands) async fn run(ctx: Context, command: CreateCommand) -> Result<i32> {
    match command {
        CreateCommand::Start(args) => start::run(&ctx.typed(&*args), *args).await,
        CreateCommand::Contribute(args) => contribute::contribute(&ctx.typed(&args), args).await,
        CreateCommand::Convert(args) => {
            let ctx = ctx.typed(&args);
            let (mode, space) = args.named()?;
            let change = args.change();
            let space = ui::given_space(&ctx, space, args.by_item).await?;
            convert::convert(&ctx, space, mode, change).await
        }
    }
}
