use anyhow::Result;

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
    let document = shoal_rpc::openrpc::document(RELEASE);
    outln!("{}", serde_json::to_string_pretty(&document)?);
    Ok(0)
}

/// Serve the session until standard input ends, as the caller this
/// process acts as, inherited scope included.
pub(in crate::cli::commands) async fn serve(ctx: &CommandContext<RpcArgs>) -> Result<i32> {
    let (input, output) = (tokio::io::stdin(), tokio::io::stdout());
    shoal_rpc::session::serve(ctx.paths.clone(), RELEASE, input, output).await?;
    Ok(0)
}
