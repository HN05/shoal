use anyhow::Result;

use crate::cli::{
    args::run::RunArgs,
    commands::{configured, exec},
    context::Context,
    ui,
};

pub(in crate::cli::commands) async fn run(ctx: Context, args: RunArgs) -> Result<i32> {
    let ctx = ctx.typed(&args);
    let workspace = ui::given_space(&ctx, args.workspace, args.by_item).await?;
    match args.name {
        Some(name) => {
            let flags = (args.now, args.attached);
            configured::run(&ctx, &name, workspace, flags, args.args).await
        }
        None if args.args.is_empty() => configured::list(&ctx, workspace).await,
        None => exec::exec(&ctx, workspace, (args.now, args.attached), args.args).await,
    }
}
