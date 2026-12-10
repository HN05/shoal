use anyhow::Result;

use super::selection::chosen;
use crate::{
    cli::{
        args::repository::{RepoShareArgs, RepoUnshareArgs},
        context::CommandContext,
        leaf::{Effect, LeafCommand, Prints},
        output::Palette,
        ui,
    },
    model::Repository,
};

impl LeafCommand for RepoShareArgs {
    const PATH: &'static [&'static str] = &["repo", "share"];
    const EFFECT: Effect = Effect::Action;
    type Output = Repository;
}

impl LeafCommand for RepoUnshareArgs {
    const PATH: &'static [&'static str] = &["repo", "unshare"];
    const EFFECT: Effect = Effect::Action;
    type Output = Repository;
}

pub(super) async fn share<C: Prints<Repository>>(
    ctx: &CommandContext<C>,
    repository: Option<String>,
    shared: bool,
) -> Result<i32> {
    let repository = chosen(ctx, repository).await?;
    let repo = crate::client::repositories::share(&ctx.paths, repository, shared).await?;
    let done = match shared {
        true => "Shared",
        false => "Stopped sharing",
    };
    let label = ui::repository_label(&repo, Palette::stdout(ctx.json));
    ctx.emit(&format!("{done} {label}"), repo)?;
    Ok(0)
}
