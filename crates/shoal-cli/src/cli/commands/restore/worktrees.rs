use anyhow::{Context as _, Result, ensure};
use shoal_ids::worktree_ids::WorktreeNumber;
use shoal_protocol::model::{RestoredWorktree, WorktreeSelector};

use crate::cli::args::sessions::{RestoreArgs, RestoreTarget};
use crate::cli::args::space_arg::SpaceArg;
use crate::cli::context::CommandContext;
use crate::client::output::restore::Restored;
use crate::state::WorkspaceState;

/// The spaces among `targets`, and the removed worktrees.
pub(in crate::cli::commands) fn split(
    targets: Vec<RestoreTarget>,
) -> (Vec<SpaceArg>, Vec<WorktreeNumber>) {
    let mut spaces = Vec::new();
    let mut worktrees = Vec::new();
    for target in targets {
        match target {
            RestoreTarget::Space(space) => spaces.push(space),
            RestoreTarget::Worktree(number) => worktrees.push(number),
        }
    }
    (spaces, worktrees)
}

/// Refuses spaces beside removed worktrees, and any option, since options
/// apply only to spaces.
pub(in crate::cli::commands) fn ensure_alone(
    args: &RestoreArgs,
    spaces: &[SpaceArg],
    worktrees: &[WorktreeNumber],
) -> Result<()> {
    ensure!(
        spaces.is_empty(),
        "restore removed worktrees apart from spaces; restore those spaces first, so their accesses come back too"
    );
    // Every field named, so a new option is refused here too.
    let RestoreArgs {
        space: _,
        by_item,
        all,
        machines,
        import,
        parent,
        checkpoint,
        discard_agent,
        execution,
        no_resume,
        now,
        focus,
        permissions,
    } = args;
    let options = *by_item != Default::default()
        || *all
        || !machines.is_empty()
        || !import.from.is_empty()
        || parent.is_some()
        || checkpoint.is_some()
        || *discard_agent
        || execution.is_some()
        || *no_resume
        || *now
        || *focus
        || !permissions.is_empty();
    let named = (worktrees.iter())
        .map(|number| format!("w{number}"))
        .collect::<Vec<_>>()
        .join(" ");
    ensure!(
        !options,
        "restoring a removed worktree takes no options; run shoal restore {named} alone"
    );
    Ok(())
}

/// Opens each removed worktree again in turn. An error once one opened
/// names those opened before it.
pub(in crate::cli::commands) async fn restore(
    ctx: &CommandContext<RestoreArgs>,
    worktrees: Vec<WorktreeNumber>,
) -> Result<i32> {
    let mut restored: Vec<RestoredWorktree> = Vec::new();
    for number in worktrees {
        let selector = WorktreeSelector::Number(number);
        let restoring = crate::client::removal::restore_worktree(&ctx.paths, selector).await;
        let opened = restoring.with_context(|| match restored.as_slice() {
            [] => format!("restore removed worktree w{number}"),
            before => format!(
                "restore removed worktree w{number}, after {}",
                labels(before)
            ),
        })?;
        set_up_restored(ctx, &opened).await?;
        restored.push(opened);
    }
    let text = (restored.iter()).map(line).collect::<Vec<_>>().join("\n");
    ctx.emit(&text, Restored::Worktrees(restored))?;
    Ok(0)
}

/// Runs the setup of the worktree `restored` opened again: for the worker
/// it gave back, as the preparation of a restored space does, else for the
/// space that holds it, as `shoal setup w12` does. A held worktree's failed
/// setup warns, so the worktrees after it still restore.
async fn set_up_restored(
    ctx: &CommandContext<RestoreArgs>,
    restored: &RestoredWorktree,
) -> Result<()> {
    let Some(worker) = &restored.worker else {
        let selector = WorktreeSelector::Id(restored.worktree.id.clone());
        let set_up =
            shoal_workers::preparation::setup_worktree(&ctx.paths, ctx, selector, None, true);
        if let Err(error) = set_up.await {
            eprintln!(
                "warning: {} is back but not set up: {error:#}",
                restored.worktree.label()
            );
        }
        return Ok(());
    };
    let worker = worker.to_workspace();
    let Some(workspace) = worker.filter(|workspace| workspace.state == WorkspaceState::Preparing)
    else {
        return Ok(());
    };
    let set_up = shoal_workers::preparation::setup_workspace(&ctx.paths, ctx, &workspace, false);
    ensure!(
        set_up.await?.is_some(),
        "the setup of {} did not finish; shoal setup {} retries it",
        workspace.name,
        shoal_selectors::Selector::from(workspace.number)
    );
    Ok(())
}

fn line(restored: &RestoredWorktree) -> String {
    let worktree = &restored.worktree;
    let mut text = format!(
        "Shoal restored {} at {}",
        worktree.label(),
        worktree.path.display()
    );
    if let Some(returning) = &restored.returning {
        let name = &returning.name;
        text.push_str(&match returning.after_turn {
            true => format!("\n{name} moves back into it once its agent's turn ends"),
            false => format!("\n{name} works in it again, with its agent stopped"),
        });
    }
    for warning in &restored.warnings {
        text.push_str(&format!("\nwarning: {warning}"));
    }
    text
}

fn labels(restored: &[RestoredWorktree]) -> String {
    let labels: Vec<String> = (restored.iter())
        .map(|restored| restored.worktree.label())
        .collect();
    format!("{} came back", labels.join(", "))
}

#[cfg(test)]
mod tests;
