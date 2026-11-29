use anyhow::Result;

use crate::cli::{
    args::run::RunArgs,
    commands::{configured, exec},
    context::Context,
};

pub(in crate::cli::commands) async fn run(ctx: Context, args: RunArgs) -> Result<i32> {
    let ctx = ctx.typed(&args);
    match args.name {
        Some(name) => configured::run(&ctx, &name, args.workspace, args.now, args.args).await,
        None if args.args.is_empty() => configured::list(&ctx, args.workspace).await,
        None => exec::exec(&ctx, args.workspace, args.now, args.args).await,
    }
}
