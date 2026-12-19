use anyhow::Result;
use shoal_rpc::session::Local;

use crate::cli::{
    args::integration::RpcArgs,
    context::CommandContext,
    leaf::{Effect, LeafCommand},
};
use crate::client::output::Text;

// The protocol stream and the OpenRPC document print in every format.
impl LeafCommand for RpcArgs {
    const PATH: &'static [&'static str] = &["rpc"];
    const EFFECT: Effect = Effect::Action;
    type Output = Text;
}

const RELEASE: &str = env!("CARGO_PKG_VERSION");

pub(in crate::cli::commands) fn schema() -> Result<i32> {
    out!("{}", shoal_rpc::openrpc::text());
    Ok(0)
}

/// Serve the session until standard input ends, as the caller this
/// process acts as, inherited scope included, from its working directory.
pub(in crate::cli::commands) async fn serve(ctx: &CommandContext<RpcArgs>) -> Result<i32> {
    let (input, output) = (tokio::io::stdin(), tokio::io::stdout());
    let local = Local {
        directory: crate::fsutil::current_dir::current_directory()?,
        env: crate::env::without_secrets(&ctx.env),
        in_own_space: super::alerts::in_own_space(ctx),
    };
    shoal_rpc::session::serve(ctx.paths.clone(), RELEASE, local, input, output).await?;
    Ok(0)
}
