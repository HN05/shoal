use anyhow::{Result, ensure};
use shoal_protocol::reach::Question;

use super::super::removal::{ensure_batch_removable, leaving};
use crate::client::output::removal::{BackgroundRemoval, Removal, Removals, Removed};
use crate::{
    cli::{
        args::lifecycle::RmArgs,
        commands::queued_agents,
        context::{CommandContext, Context},
        leaf::{Effect, LeafCommand},
        output::Style,
        ui::{self, Acting},
    },
    removal::{RemovalCheck, RemovalResult, SpaceRemovalCheck, UnsavedWork},
};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::hub::pool::PoolAnswer;
use shoal_protocol::model::SpaceRef;
use shoal_protocol::removal::RemovalChecked;
use shoal_protocol::space_names::{self, SpaceName, SpaceSelector};

mod dependencies;
use dependencies::Releases;

impl LeafCommand for RmArgs {
    const PATH: &'static [&'static str] = &["rm"];
    const EFFECT: Effect = Effect::Action;
    type Output = Removal;

    fn answer(&self) -> Option<bool> {
        Some(self.confirmation.yes)
    }
}

pub(in crate::cli::commands) async fn remove(
    ctx: &CommandContext<RmArgs>,
    args: RmArgs,
) -> Result<i32> {
    let RmArgs {
        space,
        by_item,
        confirmation,
        wait,
    } = args;
    let given = ui::given_spaces_listed(ctx, space, by_item).await?;
    let (names, sets) = (given.spaces, given.sets);
    let yes = confirmation.yes;
    // A number always names a space, never a queued launch.
    if let [SpaceSelector::Id(selector)] = names.as_slice()
        && let Some(code) = queued_agents::remove(ctx, selector.as_str()).await?
    {
        return Ok(code);
    }
    // What a removal asks first of each space it takes.
    let selected = ui::select_spaces(ctx, names, true, &removing()).await?;
    let (checks, pooled) = check_removals(ctx, selected, yes).await?;
    confirm_removals(ctx, &checks, &sets, yes)?;
    let releases = Releases::offer(ctx, &checks, &pooled, yes).await?;
    let wait = wait || releases.has_waits();
    if let ([], [pooled]) = (checks.as_slice(), pooled.as_slice()) {
        return remove_pooled_one(ctx, pooled, &releases).await;
    }
    match <[SpaceRemovalCheck; 1]>::try_from(checks) {
        Ok([check]) if pooled.is_empty() => remove_one(ctx, check, wait, &releases).await,
        Ok(checks) => remove_each(ctx, (checks.into(), pooled), wait, &releases).await,
        Err(checks) => remove_each(ctx, (checks, pooled), wait, &releases).await,
    }
}

/// Every space is checked before any is removed, so one that cannot be removed
/// leaves the others in place. A space that waits in the hub's pool goes
/// with nothing to lose.
async fn check_removals(
    ctx: &Context,
    names: Vec<SpaceSelector>,
    yes: bool,
) -> Result<(Vec<SpaceRemovalCheck>, Vec<PoolAnswer>)> {
    let mut checks: Vec<SpaceRemovalCheck> = Vec::new();
    let mut pooled = Vec::new();
    let mut refusals = Vec::new();
    let several = names.len() > 1;
    for name in names {
        let include_changes = ctx.interactive() && !yes;
        let checking = crate::client::removal::check(name.clone(), include_changes);
        let checked = match checking.send(&ctx.paths).await {
            Ok(RemovalChecked::Pooled(answer)) => {
                pooled.push(*answer);
                continue;
            }
            Ok(RemovalChecked::Space(check)) => Ok(*check),
            Err(error) => Err(error),
        };
        if !several {
            checks.push(checked?);
            continue;
        }
        match checked {
            Ok(check) if checks.iter().any(|seen| seen.space.id == check.space.id) => {}
            Ok(check) => match ensure_batch_removable(ctx, &check, ("removal", "remove")).await {
                Ok(()) => checks.push(check),
                Err(error) => refusals.push(format!("{}: {error:#}", check.space.name)),
            },
            Err(error) => refusals.push(format!("{name}: {error:#}")),
        }
    }
    ensure!(
        refusals.is_empty(),
        "cannot remove these spaces, so none was removed:\n  {}",
        refusals.join("\n  ")
    );
    Ok((checks, pooled))
}

async fn remove_pooled_one(
    ctx: &CommandContext<RmArgs>,
    pooled: &PoolAnswer,
    releases: &Releases,
) -> Result<i32> {
    let removed = remove_pooled(ctx, pooled, releases).await?;
    let message = removal_message(&pooled.space.space.name, &removed);
    ctx.emit_styled(Style::Success, &message, removed)?;
    Ok(0)
}

/// Take the start that waits in the hub's pool out of it, which records
/// nothing else of the space.
async fn remove_pooled(ctx: &Context, pooled: &PoolAnswer, releases: &Releases) -> Result<Removed> {
    let selector = SpaceSelector::id(&pooled.space.space.id);
    let unsaved = shoal_protocol::removal::NOTHING.clone();
    let result = crate::client::removal::remove(&ctx.paths, selector, unsaved).await?;
    releases.apply(ctx, &pooled.space.space.id).await;
    Ok(Removed {
        space: Some(pooled.space.space.name.clone()),
        removal: Some(result),
        background: None,
        holds: Vec::new(),
        disowned: false,
    })
}

async fn remove_one(
    ctx: &CommandContext<RmArgs>,
    check: SpaceRemovalCheck,
    wait: bool,
    releases: &Releases,
) -> Result<i32> {
    let removed = remove_checked(ctx, &check, None, wait, releases).await?;
    let message = removal_message(&check.space.name, &removed);
    ctx.emit_styled(Style::Success, &message, removed)?;
    Ok(0)
}

/// A space below another named one goes after it, and one that a removal before
/// it took, or takes in the background, is not removed again.
async fn remove_each(
    ctx: &CommandContext<RmArgs>,
    (checks, pooled): (Vec<SpaceRemovalCheck>, Vec<PoolAnswer>),
    wait: bool,
    releases: &Releases,
) -> Result<i32> {
    let checks = ancestors_first(checks);
    // Names repeat, so what a removal took is told by ID.
    let mut taken: Vec<SpaceId> = Vec::new();
    // The spaces below a space whose removal failed, which it may have
    // taken before it failed.
    let mut maybe_taken: Vec<SpaceId> = Vec::new();
    let mut report = ui::Report::new("remove");
    for pooled in &pooled {
        let name = &pooled.space.space.name;
        match remove_pooled(ctx, pooled, releases).await {
            Ok(removed) => report.done(ctx, &removal_message(name, &removed), removed),
            Err(error) => report.failed(ctx, name, &error),
        }
    }
    for check in checks {
        let (name, id) = (&check.space.name, &check.space.id);
        if taken.contains(id) || (maybe_taken.contains(id) && !present(ctx, id).await?) {
            continue;
        }
        let below = check.children.iter().map(|child| child.id.clone());
        match remove_checked(ctx, &check, Some(name), wait, releases).await {
            Ok(removed) => {
                taken.extend(below);
                report.done(ctx, &removal_message(name, &removed), removed);
            }
            Err(error) => {
                maybe_taken.extend(below);
                report.failed(ctx, name, &error);
            }
        }
    }
    report.finish(ctx, "", |removed, failed| Removals { removed, failed })
}

async fn present(ctx: &Context, id: &SpaceId) -> Result<bool> {
    let spaces = crate::client::spaces::list(&ctx.paths, Question::Control).await?;
    Ok(spaces.find(&SpaceSelector::id(id)).is_some())
}

/// A removal that takes a space below is tried first.
fn ancestors_first(checks: Vec<SpaceRemovalCheck>) -> Vec<SpaceRemovalCheck> {
    let depths: Vec<usize> = (checks.iter())
        .map(|check| {
            let id = &check.space.id;
            let takes =
                |other: &&SpaceRemovalCheck| other.children.iter().any(|child| &child.id == id);
            checks.iter().filter(takes).count()
        })
        .collect();
    let mut ordered: Vec<_> = depths.into_iter().zip(checks).collect();
    ordered.sort_by_key(|(depth, _)| *depth);
    ordered.into_iter().map(|(_, check)| check).collect()
}

/// It deletes only the unsaved work it saw: more appearing meanwhile makes the
/// daemon refuse.
async fn remove_checked(
    ctx: &Context,
    check: &SpaceRemovalCheck,
    name: Option<&SpaceName>,
    wait: bool,
    releases: &Releases,
) -> Result<Removed> {
    let (removal, background) = match wait {
        true => (Some(finish_removal(ctx, check).await?), None),
        false => (None, Some(start_removal(ctx, check).await?)),
    };
    releases.apply(ctx, &check.space.id).await;
    for child in &check.children {
        releases.apply(ctx, &child.id).await;
    }
    Ok(Removed {
        space: name.cloned(),
        removal,
        background,
        holds: check.space.holds.clone(),
        disowned: (check.worktree.as_ref()).is_some_and(|worktree| worktree.disowned),
    })
}

async fn finish_removal(ctx: &Context, check: &SpaceRemovalCheck) -> Result<RemovalResult> {
    let unsaved = UnsavedWork::confirming(check);
    let selector = SpaceSelector::id(&check.space.id);
    let removal = crate::client::removal::remove(&ctx.paths, selector, unsaved);
    let result = leaving(ctx, &check.space, removal).await?;
    if let Some(error) = &result.hook_error {
        eprintln!("warning: {error}");
    }
    Ok(result)
}

async fn start_removal(ctx: &Context, check: &SpaceRemovalCheck) -> Result<BackgroundRemoval> {
    let unsaved = UnsavedWork::confirming(check);
    let selector = SpaceSelector::id(&check.space.id);
    let removal = crate::client::removal::start(&ctx.paths, selector, unsaved);
    leaving(ctx, &check.space, removal).await?;
    Ok(BackgroundRemoval {
        children: check
            .children
            .iter()
            .map(|child| child.name.clone())
            .collect(),
    })
}

/// Lists what the removal takes beyond the spaces named: each set's
/// members, the spaces below each space and its unsaved work, and asks
/// unless `yes` answered, which prints the list instead.
fn confirm_removals(
    ctx: &Context,
    checks: &[SpaceRemovalCheck],
    sets: &[ui::SetSpaces],
    yes: bool,
) -> Result<()> {
    let losses: Vec<(String, Vec<String>)> = (checks.iter())
        .map(|check| (check.space.name.to_string(), removal_losses(ctx, check)))
        .collect();
    if sets.is_empty() && losses.iter().all(|(_, lines)| lines.is_empty()) {
        return Ok(());
    }
    let action = format!("{}{}", ui::listing(sets), removal_action(checks));
    if yes {
        if !ctx.json {
            eprintln!("{}", ui::losses_text(&action, &losses));
        }
        return Ok(());
    }
    ensure!(
        ui::confirm_losses(ctx, &action, &losses, "--yes")?,
        "removal canceled"
    );
    Ok(())
}

fn removal_action(checks: &[SpaceRemovalCheck]) -> String {
    match checks {
        [check] => format!("Remove space: {}", check.space.name),
        _ => format!(
            "Remove {} spaces: {}",
            checks.len(),
            (checks.iter())
                .map(|check| check.space.name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

/// Nothing in a disposable space counts.
fn removal_losses(ctx: &Context, check: &SpaceRemovalCheck) -> Vec<String> {
    let children = children_loss(
        &check.children,
        &check.disposable_children,
        check.space.disposable,
    );
    let mut lines: Vec<String> = children.into_iter().collect();
    let worktree = check.worktree.as_ref();
    lines.extend(worktree.and_then(disowned_loss));
    lines.extend(worktree.map(unsaved_losses).unwrap_or_default());
    if !check.space.disposable {
        lines.extend(super::super::holds::losses(&check.space.holds));
    }
    if ctx.interactive() {
        lines.extend(worktree.map(changed_files).unwrap_or_default());
    }
    lines
}

/// Every space below, which the removal takes beyond the one named: those
/// `shoal restore` brings back, then the disposable ones, which keep no
/// record to restore. Below a disposable space, whose removal loses nothing
/// that counts, a disposable one is left out.
fn children_loss(
    children: &[SpaceRef],
    disposable: &[SpaceId],
    removed_disposable: bool,
) -> Option<String> {
    let (gone, kept): (Vec<&SpaceRef>, Vec<&SpaceRef>) =
        (children.iter()).partition(|child| disposable.contains(&child.id));
    let names = |spaces: &[&SpaceRef]| -> String {
        let names: Vec<&str> = spaces.iter().map(|space| space.name.as_str()).collect();
        names.join(", ")
    };
    let gone = match removed_disposable {
        true => Vec::new(),
        false => gone,
    };
    match (kept.is_empty(), gone.is_empty()) {
        (true, true) => None,
        (false, true) => Some(format!(
            "Removes the spaces below it first, whatever their work or holds; shoal restore brings each back: {}",
            names(&kept)
        )),
        (true, false) => Some(format!(
            "Removes the disposable spaces below it first, which keep no record to restore: {}",
            names(&gone)
        )),
        (false, false) => Some(format!(
            "Removes the spaces below it first, whatever their work or holds; shoal restore brings each back: {}; the disposable ones keep no record to restore: {}",
            names(&kept),
            names(&gone)
        )),
    }
}

/// Git no longer knows the worktree, so removal reads what is left there
/// against its branch. None for a disposable workspace, whose files count for
/// nothing.
fn disowned_loss(check: &RemovalCheck) -> Option<String> {
    (check.disowned && !check.workspace.disposable).then(|| {
        "Git no longer knows its worktree, so files left there that differ from its branch count as uncommitted; the branch stays.".into()
    })
}

fn unsaved_losses(check: &RemovalCheck) -> Vec<String> {
    let unsaved = check.unsaved_work();
    if unsaved.is_empty() {
        return Vec::new();
    }
    let mut lines: Vec<String> = (unsaved.iter())
        .map(|work| format!("Deletes: {work}"))
        .collect();
    lines.push(if !check.dirty || check.unsaved_files_archived {
        "shoal restore brings them back until the checkpoint expires.".into()
    } else {
        "The checkpoint cannot keep all the uncommitted files (they include a nested repository, a changed submodule or an untracked file too large for a checkpoint), so they cannot be restored.".into()
    });
    lines
}

fn changed_files(check: &RemovalCheck) -> Vec<String> {
    if check.changed_files.is_empty() && check.changed_files_omitted == 0 {
        return Vec::new();
    }
    let mut lines = vec!["Uncommitted changes and untracked files (Git status):".to_owned()];
    lines.extend(check.changed_files.iter().map(|file| format!("  {file}")));
    if check.changed_files_omitted > 0 {
        lines.push(format!(
            "  ... {} more entries omitted; run git status in the workspace for the full list",
            check.changed_files_omitted
        ));
    }
    lines
}

fn removal_message(name: &SpaceName, removed: &Removed) -> String {
    let (mut message, also) = match &removed.removal {
        Some(result) => match &result.branch {
            Some(branch) if !result.branch_outcome.is_deleted() => (
                format!("Removed {name}; kept Git branch {branch}"),
                "removed",
            ),
            _ => (format!("Removed {name}"), "removed"),
        },
        None => (format!("Removing {name}"), "removing"),
    };
    if !removed.children().is_empty() {
        message.push_str(&format!(
            "; also {also} {}",
            space_names::join(removed.children(), ", ")
        ));
    }
    if removed.disowned {
        message.push_str(match removed.removal {
            Some(_) => "; Git no longer knew its worktree",
            None => "; Git no longer knows its worktree",
        });
    }
    message
}

pub(in crate::cli::commands) fn removing() -> Acting {
    Acting::request(|space| crate::client::removal::check(space, false))
}

#[cfg(test)]
mod tests;
