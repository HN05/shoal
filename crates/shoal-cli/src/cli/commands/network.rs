//! `shoal network` and `shoal daemon connect`.
use anyhow::Result;

use crate::cli::{args::network::NetworkCommand, context::Context};

mod members;
mod membership;
mod pairing;
mod relay;
mod renaming;
mod rollouts;

pub(in crate::cli::commands) use members::role_line;
pub(in crate::cli::commands) use relay::relay;
pub(in crate::cli::commands) use rollouts::{machine_lines, rollout_line};

pub(in crate::cli::commands) async fn run(ctx: Context, command: NetworkCommand) -> Result<i32> {
    match command {
        NetworkCommand::Pair(args) => pairing::pair(&ctx.typed(&args)).await,
        NetworkCommand::Join(args) => membership::join(&ctx.typed(&args), args).await,
        NetworkCommand::Leave(args) => membership::leave(&ctx.typed(&args)).await,
        NetworkCommand::Ls(args) => members::list(&ctx.typed(&args)).await,
        NetworkCommand::Revoke(args) => members::revoke(&ctx.typed(&args), args.member).await,
        NetworkCommand::Rename(args) => renaming::rename(&ctx.typed(&args), args).await,
    }
}
