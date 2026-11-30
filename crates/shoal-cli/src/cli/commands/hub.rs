//! `shoal hub` and `shoal daemon connect`.
use anyhow::Result;

use crate::cli::{args::hub::HubCommand, context::Context};

mod members;
mod membership;
mod pairing;
mod relay;
mod renaming;
mod updating;

pub(in crate::cli::commands) use members::role_line;
pub(in crate::cli::commands) use relay::relay;

pub(in crate::cli::commands) async fn run(ctx: Context, command: HubCommand) -> Result<i32> {
    match command {
        HubCommand::Pair(args) => pairing::pair(&ctx.typed(&args)).await,
        HubCommand::Join(args) => membership::join(&ctx.typed(&args), args).await,
        HubCommand::Leave(args) => membership::leave(&ctx.typed(&args)).await,
        HubCommand::Ls(args) => members::list(&ctx.typed(&args)).await,
        HubCommand::Revoke(args) => members::revoke(&ctx.typed(&args), args.member).await,
        HubCommand::Rename(args) => renaming::rename(&ctx.typed(&args), args).await,
        HubCommand::Update(args) => updating::update(&ctx.typed(&args)).await,
    }
}
