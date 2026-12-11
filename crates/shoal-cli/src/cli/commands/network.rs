use anyhow::Result;

use crate::cli::{args::network::NetworkCommand, context::Context};

mod devices;
mod members;
mod membership;
mod pairing;
mod relay;
mod renaming;
mod revoking;
mod rollouts;

pub(in crate::cli::commands) use members::role_line;
pub(in crate::cli::commands) use relay::relay;
pub(in crate::cli::commands) use rollouts::{machine_lines, rollout_line};

pub(in crate::cli::commands) async fn run(ctx: Context, command: NetworkCommand) -> Result<i32> {
    match command {
        NetworkCommand::Pair(args) => pairing::pair(&ctx.typed(&args)).await,
        NetworkCommand::Join(args) => membership::join(&ctx.typed(&args), args).await,
        NetworkCommand::Leave(args) => membership::leave(&ctx.typed(&args)).await,
        NetworkCommand::Ls(args) => match args.devices {
            true => devices::list(&ctx.typed(&args)).await,
            false => members::list(&ctx.typed(&args)).await,
        },
        NetworkCommand::Revoke(args) => revoking::revoke(&ctx.typed(&args), args).await,
        NetworkCommand::Rename(args) => renaming::rename(&ctx.typed(&args), args).await,
    }
}
