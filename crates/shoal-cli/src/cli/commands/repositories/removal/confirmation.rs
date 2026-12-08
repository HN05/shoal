//! What `shoal repo rm` asks the user to confirm.
use std::path::PathBuf;

use anyhow::Result;
use shoal_protocol::model::{RepositoryRemovalPreview, SpaceWork, WorktreeWork};

use super::{Target, machine_name, request};
use crate::cli::context::Context;

/// The removal of `targets`, each machine's spaces and their work as the
/// machine reads them now, and the worktrees outside Shoal that `force`
/// deletes, or, where it cannot read them for the caller, what this machine
/// knows of the target and why.
pub(super) async fn describe(ctx: &Context, targets: &[Target], force: bool) -> Result<String> {
    let mut blocks = Vec::new();
    for target in targets {
        let (selector, machine) = request(target);
        let preview = crate::client::repositories::preview_removal(&ctx.paths, selector, machine);
        // A caller that may remove it only with approval reads no preview,
        // yet asks for the removal, which the daemon decides.
        blocks.push(
            match ctx.progress("Reading what removal deletes", preview).await {
                Ok(preview) => block(&preview, machine_name(target).as_deref(), force),
                Err(error) => unread(target, &error),
            },
        );
    }
    blocks.push(
        "Deletes: checkout, all Shoal workspaces and their resources\nWork:    uncommitted and unpushed changes are permanently lost"
            .to_owned(),
    );
    Ok(blocks.join("\n\n"))
}

/// The removal of `targets` in one line, for a refusal that asks for
/// `--yes`.
pub(super) fn briefly(targets: &[Target]) -> String {
    let named: Vec<String> = (targets.iter())
        .map(|target| match target {
            Target::Here(local) => local.display_name().to_owned(),
            Target::Elsewhere(other) => format!("{} on {}", other.name(), other.machine),
        })
        .collect();
    format!("Delete repository {}", named.join(", "))
}

fn unread(target: &Target, error: &anyhow::Error) -> String {
    let named = match target {
        Target::Here(local) => format!(
            "Delete repository: {}\nSource: {}\nCheckout: {}",
            local.display_name(),
            local.source,
            local.path.display()
        ),
        Target::Elsewhere(other) => format!(
            "Delete repository: {} on {}\nSource: {}",
            other.name(),
            other.machine,
            other.source()
        ),
    };
    format!("{named}\nSpaces: not listed: {error:#}")
}

fn block(preview: &RepositoryRemovalPreview, machine: Option<&str>, force: bool) -> String {
    let repository = &preview.repository;
    let on = machine
        .map(|machine| format!(" on {machine}"))
        .unwrap_or_default();
    let mut lines = vec![
        format!("Delete repository: {}{on}", repository.display_name()),
        format!("Source: {}", repository.source),
        format!("Checkout: {}", repository.path.display()),
    ];
    for (index, space) in preview.spaces.iter().enumerate() {
        let label = if index == 0 { "Spaces:" } else { "" };
        lines.push(format!("{label:<8}{}", space_line(space)));
    }
    lines.extend(foreign_worktrees(&preview.foreign_worktrees, force));
    lines.join("\n")
}

/// The lines that list the worktrees outside Shoal of `paths`, which the
/// removal deletes when `force`d and is refused for otherwise.
fn foreign_worktrees(paths: &[PathBuf], force: bool) -> Vec<String> {
    if paths.is_empty() {
        return Vec::new();
    }
    let heading = match force {
        true => "Worktrees outside Shoal, which --force deletes:",
        false => "Worktrees outside Shoal, which refuse the removal without --force:",
    };
    let listed = paths.iter().map(|path| format!("  {}", path.display()));
    std::iter::once(heading.to_owned()).chain(listed).collect()
}

fn space_line(space: &SpaceWork) -> String {
    let named = format!("{} {}", space.number, space.space.name);
    let lost = match (space.space.worktree.is_some(), space.work) {
        (false, _) => Vec::new(),
        (true, None) => vec!["work unknown: its worktree cannot be read".to_owned()],
        (true, Some(work)) => lost(work),
    };
    match lost.is_empty() {
        true => named,
        false => format!("{named}: {}", lost.join(", ")),
    }
}

fn lost(work: WorktreeWork) -> Vec<String> {
    let mut lost = Vec::new();
    if work.dirty {
        lost.push("uncommitted files".to_owned());
    }
    match work.unpushed_commits {
        0 => {}
        1 => lost.push("1 unpushed commit".to_owned()),
        count => lost.push(format!("{count} unpushed commits")),
    }
    lost
}

#[cfg(test)]
mod tests;
