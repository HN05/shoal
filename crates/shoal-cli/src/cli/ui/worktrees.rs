use shoal_ids::space_ids::SpaceNumber;
use std::path::PathBuf;

use anyhow::{Context as _, Result, ensure};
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
    let directory = current_directory()?.context("cannot locate the current directory")?;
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

pub async fn select_worktree(
    ctx: &Context,
    explicit: Option<SpaceSelector>,
    acting: &Acting,
    action: Option<&str>,
) -> Result<SpaceSelector> {
    let selected = match worktree_target(ctx, explicit).await? {
        Some(target) => {
            if let Some(action) = action {
                target.confirm(ctx, action)?;
            }
            target.workspace
        }
        None => pick_worktree(ctx, acting).await?,
    };
    record_workspace(ctx, &selected).await;
    Ok(selected)
}
