use anyhow::Result;

use crate::cli::{
    args::lifecycle::LifecycleCommand,
    commands::{absorb, cleanup, spaces, stop, transfer, turns},
    context::Context,
};
use shoal_protocol::processes::Selection;

pub(in crate::cli::commands) async fn run(ctx: Context, command: LifecycleCommand) -> Result<i32> {
    match command {
        LifecycleCommand::Stop(args) => {
            let ctx = ctx.typed(&args);
            let spaces = args.targets.space.clone();
            match (args.interrupt, args.processes, args.leftovers) {
                (true, _, _) => turns::interrupt(&ctx, spaces).await,
                (_, true, _) => stop::processes(&ctx, spaces, Selection::Processes).await,
                (_, _, true) => stop::processes(&ctx, spaces, Selection::Leftovers).await,
                _ => stop::run(&ctx, args).await,
            }
        }
        LifecycleCommand::Rm(args) => spaces::remove(&ctx.typed(&args), args).await,
        LifecycleCommand::Absorb(args) => absorb::run(&ctx.typed(&args), args).await,
        LifecycleCommand::Cleanup { kind, args } => cleanup::run(ctx, kind, args).await,
        LifecycleCommand::Move(args) => transfer::run(&ctx.typed(&args), args).await,
    }
}
