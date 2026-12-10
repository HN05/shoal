use anyhow::Result;

use crate::cli::{
    args::workspace::CdArgs,
    context::CommandContext,
    leaf::{Effect, LeafCommand},
    recent, shell,
    ui::{self, Acting},
};
use crate::client::output::workspaces::Directory;
use shoal_protocol::space_names::SpaceSelector;

impl LeafCommand for CdArgs {
    const PATH: &'static [&'static str] = &["cd"];
    const EFFECT: Effect = Effect::Read;
    type Output = Directory;
}

pub(in crate::cli::commands) async fn cd(
    ctx: &CommandContext<CdArgs>,
    workspace: Option<SpaceSelector>,
) -> Result<i32> {
    let workspace = match workspace {
        Some(workspace) => ui::explicit_workspace(ctx, workspace).await?,
        // The shell goes on in the worktree on this machine.
        None => SpaceSelector::Id(ui::workspace_picker(ctx, &entering()).await?),
    };
    let workspace = crate::client::spaces::enter(workspace)
        .send(&ctx.paths)
        .await?;
    recent::record_move(ctx, &SpaceSelector::id(&workspace.id)).await;
    navigate(ctx, workspace.workdir.path())?;
    Ok(0)
}

fn navigate(ctx: &CommandContext<CdArgs>, path: &std::path::Path) -> Result<()> {
    let directory = Directory {
        path: path.to_owned(),
    };
    ctx.emit(&path.display().to_string(), directory)?;
    shell::navigate(ctx, path)
}

/// Only this machine has the workspace's directory.
pub(super) fn entering() -> Acting {
    Acting::here(crate::client::spaces::enter)
}
