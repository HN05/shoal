use anyhow::Result;

use super::selection::chosen;
use crate::cli::{
    args::repository::RepoConfigArgs,
    context::CommandContext,
    leaf::{Effect, LeafCommand},
};
use crate::client::output::repositories::LocalConfig;

impl LeafCommand for RepoConfigArgs {
    const PATH: &'static [&'static str] = &["repo", "config"];
    const EFFECT: Effect = Effect::Action;
    type Output = LocalConfig;
}

pub(super) async fn show(
    ctx: &CommandContext<RepoConfigArgs>,
    repository: Option<String>,
) -> Result<i32> {
    let repository = chosen(ctx, repository).await?;
    let config = crate::client::repositories::local_config(&ctx.paths, repository).await?;
    ctx.show(config, render)?;
    Ok(0)
}

fn render(config: &LocalConfig) {
    outln!("{}", config.path.display());
    match &config.toml {
        Some(text) => out!("{text}"),
        None => eprintln!("No local config; create the file to add one"),
    }
}
