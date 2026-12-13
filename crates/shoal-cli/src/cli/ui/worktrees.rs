use std::path::PathBuf;

use anyhow::{Context as _, Result, ensure};
use shoal_protocol::space_names::SpaceSelector;

use super::{
    Acting, current_directory, named_space, record_workspace, require_one_of, workspace_picker,
};
use crate::cli::context::Context;

pub struct Worktree {
    pub workspace: SpaceSelector,
    pub directory: PathBuf,
}

pub async fn containing_worktree(
    ctx: &Context,
    selected: Option<SpaceSelector>,
    action: Option<&str>,
) -> Result<Option<Worktree>> {
    let directory = current_directory()?.context("cannot locate the current directory")?;
    let inferred = selected.is_none();
    let found =
        crate::client::spaces::containing_worktree(&ctx.paths, directory.clone(), selected).await?;
    let Some((id, number)) = found else {
        return Ok(None);
    };
    if inferred
        && ctx.interactive()
        && let Some(action) = action
    {
        let question = format!(
            "{action} in workspace {} containing {}?",
            SpaceSelector::Number(number),
            directory.display()
        );
        ensure!(super::offer(ctx, &question)?, "cancelled");
    }
    Ok(Some(Worktree {
        workspace: SpaceSelector::Id(id),
        directory,
    }))
}

pub async fn worktree_target(
    ctx: &Context,
    explicit: Option<SpaceSelector>,
    action: Option<&str>,
) -> Result<Option<SpaceSelector>> {
    if let Some(selector) = explicit {
        return Ok(Some(named_space(ctx, selector).await?));
    }
    Ok(containing_worktree(ctx, None, action)
        .await?
        .map(|found| found.workspace))
}

pub async fn pick_worktree(ctx: &Context, acting: &Acting) -> Result<SpaceSelector> {
    require_one_of(ctx, "workspace", &["workspace", "space", "target"])?;
    Ok(SpaceSelector::Id(workspace_picker(ctx, acting).await?))
}

pub async fn select_worktree(
    ctx: &Context,
    explicit: Option<SpaceSelector>,
    acting: &Acting,
    action: Option<&str>,
) -> Result<SpaceSelector> {
    let selected = match worktree_target(ctx, explicit, action).await? {
        Some(selected) => selected,
        None => pick_worktree(ctx, acting).await?,
    };
    record_workspace(ctx, &selected).await;
    Ok(selected)
}
