use shoal_ids::space_ids::SpaceNumber;
use std::path::PathBuf;

use anyhow::{Context as _, Result, ensure};
use shoal_protocol::model::{WorktreeAccess, WorktreeRef, WorktreeSelector};
use shoal_protocol::reach::Question;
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

/// The worktree `explicit` names, else the one that contains the current
/// directory, which a terminal confirms for `action`, else one a
/// terminal's picker picks among the worktrees the caller's spaces read.
/// Refuses without a terminal when no worktree contains the directory.
pub async fn worktree_for(
    ctx: &Context,
    explicit: Option<WorktreeSelector>,
    action: &str,
) -> Result<WorktreeRef> {
    if let Some(selector) = explicit {
        let found = crate::client::spaces::find_worktree(&ctx.paths, Some(selector.clone()), None);
        return found
            .await?
            .with_context(|| format!("no worktree {selector}"));
    }
    let directory = current_directory()?;
    let found = match &directory {
        Some(directory) => {
            let found =
                crate::client::spaces::find_worktree(&ctx.paths, None, Some(directory.clone()));
            found.await?
        }
        None => None,
    };
    if let (Some(found), Some(directory)) = (found, &directory) {
        if ctx.interactive() {
            let question = format!(
                "{action} {} containing {}?",
                found.label(),
                directory.display()
            );
            ensure!(super::offer(ctx, &question)?, "cancelled");
        }
        return Ok(found);
    }
    ensure!(
        ctx.interactive(),
        "no worktree contains this directory; name the worktree, as w12"
    );
    let spaces = crate::client::spaces::list(&ctx.paths, Question::Read).await?;
    let worktrees = accessed_worktrees(&spaces.0);
    ensure!(
        !worktrees.is_empty(),
        "no worktree to pick; name the worktree, as w12"
    );
    let entries = (worktrees.iter())
        .map(|access| {
            let worktree = &access.worktree;
            let label = format!(
                "w{}  {}  {}",
                worktree.number,
                access.name(),
                worktree.path.display()
            );
            (worktree.id.to_string(), label)
        })
        .collect();
    let picked = super::picker::pick(ctx, "worktree", entries)?;
    (worktrees.into_iter())
        .find(|access| access.worktree.id.as_str() == picked)
        .map(|access| access.worktree.clone())
        .context("the picked worktree is not among those offered")
}

/// Each worktree a space among `spaces` has access to, once, a worktree
/// whose worker is gone among them.
fn accessed_worktrees(spaces: &[shoal_protocol::model::Space]) -> Vec<&WorktreeAccess> {
    let mut worktrees: Vec<&WorktreeAccess> = Vec::new();
    for access in spaces.iter().flat_map(|space| &space.accesses) {
        if !(worktrees.iter()).any(|seen| seen.worktree.id == access.worktree.id) {
            worktrees.push(access);
        }
    }
    worktrees
}

#[cfg(test)]
mod tests;
