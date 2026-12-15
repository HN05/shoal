use anyhow::Result;

use crate::cli::{
    args::lifecycle::LifecycleCommand,
    commands::{absorb, cleanup, spaces, stop, transfer, turns},
    context::Context,
    ui,
};
use shoal_protocol::processes::Selection;

pub(in crate::cli::commands) async fn run(ctx: Context, command: LifecycleCommand) -> Result<i32> {
    match command {
        LifecycleCommand::Interrupt(args) => turns::interrupt(&ctx.typed(&args), args).await,
        LifecycleCommand::Stop(args) => {
            let ctx = ctx.typed(&args);
            let targets = ui::space_targets(&ctx, args.targets).await?;
            match (args.processes, args.leftovers) {
                (true, _) => stop::processes(&ctx, targets.space, Selection::Processes).await,
                (_, true) => stop::processes(&ctx, targets.space, Selection::Leftovers).await,
                _ => stop::run(&ctx, targets, args.yes, args.skip_children).await,
            }
        }
        LifecycleCommand::Rm(args) => spaces::remove(&ctx.typed(&args), args).await,
        LifecycleCommand::Absorb(args) => absorb::run(&ctx.typed(&args), args).await,
        LifecycleCommand::Cleanup { kind, args } => cleanup::run(ctx, kind, args).await,
        LifecycleCommand::Move(args) => transfer::run(&ctx.typed(&args), args).await,
    }
}
