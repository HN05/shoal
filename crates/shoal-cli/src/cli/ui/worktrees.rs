use shoal_ids::space_ids::SpaceNumber;
use std::path::PathBuf;

use anyhow::{Result, ensure};
use shoal_protocol::space_names::SpaceSelector;

use super::{
    Acting, current_directory, named_space, record_workspace, require_one_of, workspace_picker,
};
use crate::cli::context::Context;

pub struct WorktreeTarget {
    pub workspace: SpaceSelector,
    inferred: Option<(SpaceNumber, PathBuf)>,
}

impl WorktreeTarget {
    pub fn named(workspace: SpaceSelector) -> Self {
        Self {
            workspace,
            inferred: None,
        }
    }

    pub fn needs_confirmation(&self, ctx: &Context) -> bool {
        ctx.interactive() && self.inferred.is_some()
    }

    pub fn confirm(&self, ctx: &Context, action: &str) -> Result<()> {
        if ctx.interactive()
            && let Some((number, directory)) = &self.inferred
        {
            let question = format!(
                "{action} in workspace {} containing {}?",
                SpaceSelector::Number(*number),
                directory.display()
            );
            ensure!(super::offer(ctx, &question)?, "cancelled");
        }
        Ok(())
    }

    pub async fn process_directory(&self, ctx: &Context) -> Result<Option<PathBuf>> {
        if let Some((_, directory)) = &self.inferred {
            return Ok(Some(directory.clone()));
        }
        Ok(containing_worktree(ctx, Some(self.workspace.clone()))
            .await?
            .map(|(_, _, directory)| directory))
    }
}

async fn containing_worktree(
    ctx: &Context,
    selected: Option<SpaceSelector>,
) -> Result<Option<(SpaceSelector, SpaceNumber, PathBuf)>> {
    let Some(directory) = current_directory()? else {
        return Ok(None);
    };
    let found =
        crate::client::spaces::containing_worktree(&ctx.paths, directory.clone(), selected).await?;
    Ok(found.map(|(id, number)| (SpaceSelector::Id(id), number, directory)))
}

pub async fn worktree_target(
    ctx: &Context,
    explicit: Option<SpaceSelector>,
) -> Result<Option<WorktreeTarget>> {
    if let Some(selector) = explicit {
        return Ok(Some(WorktreeTarget::named(
            named_space(ctx, selector).await?,
        )));
    }
    Ok(containing_worktree(ctx, None)
        .await?
        .map(|(workspace, number, directory)| WorktreeTarget {
            workspace,
            inferred: Some((number, directory)),
        }))
}

pub async fn pick_worktree(ctx: &Context, acting: &Acting) -> Result<SpaceSelector> {
    require_one_of(ctx, "workspace", &["workspace", "space", "target"])?;
    Ok(SpaceSelector::Id(workspace_picker(ctx, acting).await?))
}

pub async fn choose_worktree(
    ctx: &Context,
    explicit: Option<SpaceSelector>,
    acting: &Acting,
) -> Result<WorktreeTarget> {
    let selected = match worktree_target(ctx, explicit).await? {
        Some(target) => target,
        None => WorktreeTarget::named(pick_worktree(ctx, acting).await?),
    };
    record_workspace(ctx, &selected.workspace).await;
    Ok(selected)
}

pub async fn select_worktree(
    ctx: &Context,
    explicit: Option<SpaceSelector>,
    acting: &Acting,
    action: Option<&str>,
) -> Result<SpaceSelector> {
    let selected = choose_worktree(ctx, explicit, acting).await?;
    if let Some(action) = action {
        selected.confirm(ctx, action)?;
    }
    Ok(selected.workspace)
}
