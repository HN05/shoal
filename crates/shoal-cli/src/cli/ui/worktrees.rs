use shoal_ids::space_ids::SpaceNumber;
use std::path::PathBuf;

use anyhow::{Context as _, Result, ensure};
use shoal_protocol::model::{
    Access, EnteredWorktree, ListedWorktree, WorktreeAccessor, WorktreeHold, WorktreeRef,
    WorktreeSelector,
};
use shoal_protocol::space_names::SpaceSelector;

use super::{
    Acting, Cell, Entries, aligned, current_directory, named_space, record_workspace,
    require_one_of, workspace_picker,
};
use crate::cli::context::Context;
use crate::cli::output::{Palette, Style};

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

/// The worktree `explicit` names, on any machine, else the one that contains
/// the current directory, which a terminal confirms for `action`, else one a
/// terminal's [`pick_accessed_worktree`] picks.
/// Refuses without a terminal when no worktree contains the directory.
pub async fn worktree_for(
    ctx: &Context,
    explicit: Option<WorktreeSelector>,
    action: &str,
) -> Result<WorktreeSelector> {
    match explicit {
        Some(selector) => Ok(selector),
        None => Ok(WorktreeSelector::Number(
            containing_or_picked(ctx, action).await?.number,
        )),
    }
}

/// [`worktree_for`] on this machine.
pub async fn worktree_here_for(
    ctx: &Context,
    explicit: Option<WorktreeSelector>,
    action: &str,
) -> Result<WorktreeRef> {
    let Some(selector) = explicit else {
        return containing_or_picked(ctx, action).await;
    };
    let found = crate::client::spaces::find_worktree(&ctx.paths, Some(selector.clone()), None);
    found
        .await?
        .with_context(|| format!("no worktree {selector}"))
}

/// The worktree that contains the current directory, whichever spaces have
/// access to it, which a terminal confirms for `action`.
pub async fn confirmed_containing_worktree(
    ctx: &Context,
    action: &str,
) -> Result<Option<WorktreeRef>> {
    let Some(directory) = current_directory()? else {
        return Ok(None);
    };
    let found = crate::client::spaces::find_worktree(&ctx.paths, None, Some(directory.clone()));
    let Some(found) = found.await? else {
        return Ok(None);
    };
    if ctx.interactive() {
        let question = format!(
            "{action} {} containing {}?",
            found.label(),
            directory.display()
        );
        ensure!(super::offer(ctx, &question)?, "cancelled");
    }
    Ok(Some(found))
}

async fn containing_or_picked(ctx: &Context, action: &str) -> Result<WorktreeRef> {
    if let Some(found) = confirmed_containing_worktree(ctx, action).await? {
        return Ok(found);
    }
    let refusal = "no worktree contains this directory; name the worktree, as w12";
    Ok(pick_accessed_worktree(ctx, refusal).await?.worktree)
}

/// A worktree a terminal's picker picks among those the caller's spaces
/// reach, which it lists by space. Refuses with `refusal` without a terminal.
pub async fn pick_accessed_worktree(ctx: &Context, refusal: &str) -> Result<EnteredWorktree> {
    pick_offered_worktree(ctx, refusal, |_| true).await
}

/// [`pick_accessed_worktree`] among the worktrees whose directory is on this
/// machine, which a command can enter.
pub async fn pick_enterable_worktree(ctx: &Context, refusal: &str) -> Result<EnteredWorktree> {
    pick_offered_worktree(ctx, refusal, |worktree| worktree.path.is_dir()).await
}

async fn pick_offered_worktree(
    ctx: &Context,
    refusal: &str,
    offered: impl Fn(&WorktreeRef) -> bool,
) -> Result<EnteredWorktree> {
    ensure!(ctx.interactive(), "{refusal}");
    let mut listed = crate::client::spaces::list_worktrees()
        .send(&ctx.paths)
        .await?;
    listed.retain(|listed| offered(&listed.worktree));
    let rows = by_space(&listed);
    ensure!(
        !rows.is_empty(),
        "no worktree to pick; name the worktree, as w12"
    );
    let entries = picker_entries(&rows, Palette::stderr(ctx.json));
    let picked = super::picker::pick(ctx, "Worktree> ", entries)?;
    let (accessor, worktree) = (picked.parse().ok())
        .and_then(|row: usize| rows.get(row))
        .context("the picked worktree is not among those offered")?;
    Ok(EnteredWorktree {
        space: accessor.id.clone(),
        worktree: (*worktree).clone(),
    })
}

/// Each space with access to a worktree among `listed`, with each worktree
/// it reaches, in order of space and then of worktree.
fn by_space(listed: &[ListedWorktree]) -> Vec<(&WorktreeAccessor, &WorktreeRef)> {
    let mut rows: Vec<_> = (listed.iter())
        .flat_map(|listed| {
            let worktree = &listed.worktree;
            listed
                .accessors
                .iter()
                .map(move |accessor| (accessor, worktree))
        })
        .collect();
    rows.sort_by_key(|(accessor, worktree)| (accessor.number, worktree.number));
    rows
}

fn picker_entries(rows: &[(&WorktreeAccessor, &WorktreeRef)], palette: Palette) -> Entries {
    let cells = (rows.iter())
        .map(|(accessor, worktree)| {
            let [space, access, hold] = accessor_cells(accessor);
            let number = (format!("w{}", worktree.number), None);
            [
                space,
                number,
                access,
                hold,
                (location(worktree), Some(Style::Muted)),
            ]
        })
        .collect();
    (aligned(cells, palette).into_iter().enumerate())
        .map(|(row, label)| (row.to_string(), label))
        .collect()
}

/// A space's access to a worktree and its hold on it, as `shoal worktree ls`
/// and the worktree picker show them.
pub fn accessor_cells(accessor: &WorktreeAccessor) -> [Cell; 3] {
    let access = match (accessor.access, accessor.works_there) {
        (Access::Read, false) => "reads",
        (Access::Write, false) => "writes",
        (Access::Read, true) => "reads, works there",
        (Access::Write, true) => "writes, works there",
    };
    let hold = match &accessor.hold {
        None => String::new(),
        Some(WorktreeHold { reason: None }) => "holds".to_owned(),
        Some(WorktreeHold {
            reason: Some(reason),
        }) => format!("holds: {reason}"),
    };
    [
        (accessor.label(), None),
        (access.to_owned(), Some(Style::Muted)),
        (hold, Some(Style::Muted)),
    ]
}

/// Where a worktree is, after its branch if it has one.
pub fn location(worktree: &WorktreeRef) -> String {
    match &worktree.branch {
        Some(branch) => format!("{branch} at {}", worktree.path.display()),
        None => worktree.path.display().to_string(),
    }
}

#[cfg(test)]
mod tests;
