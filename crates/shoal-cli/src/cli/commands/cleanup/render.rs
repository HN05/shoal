use super::super::worktree_access;
use super::*;
use crate::cli::{
    context::CommandContext,
    leaf::Prints,
    output::{Palette, Style},
};
pub(super) fn show<C: Prints<Report>>(ctx: &CommandContext<C>, report: Report) -> Result<i32> {
    let failed = outputs::failed(&report.cleanup)
        || (report.cleanup.caches.iter())
            .any(|caches| matches!(caches.emptying, Emptying::Failed { .. }));
    let code = match report.cleanup.retained.is_empty() && !failed {
        true => 0,
        false => 1,
    };
    ctx.show(report, |report| render(report, ctx.json))?;
    Ok(code)
}

pub(super) fn render(report: &Report, json: bool) {
    let cleanup = &report.cleanup;
    if let Some(recovery) = &cleanup.recovery {
        super::recovery::details(recovery);
    }
    if cleanup.dry_run {
        show_listing(report);
    } else {
        show_outcome(report, json);
    }
    outputs::show(cleanup);
    show_kept(cleanup);
    for line in held(cleanup, Palette::stdout(json)) {
        outln!("{line}");
    }
    let palette = Palette::stderr(json);
    for retained in &cleanup.retained {
        eprintln!(
            "{}",
            palette.paint(
                Style::Error,
                format!("Retained {}: {}", retained.space, retained.error)
            )
        );
    }
    for caches in &cleanup.caches {
        if let Emptying::Failed { error } = &caches.emptying {
            eprintln!(
                "{}",
                palette.paint(
                    Style::Error,
                    format!("Could not empty caches of {}: {error}", caches.repository)
                )
            );
        }
    }
}

fn show_listing(report: &Report) {
    let cleanup = &report.cleanup;
    let caches = |busy: bool| -> Vec<String> {
        cleanup
            .caches
            .iter()
            .filter_map(|cleanup| match &cleanup.emptying {
                Emptying::Emptied { caches } if !busy => Some((cleanup, caches)),
                Emptying::Busy { caches } if busy => Some((cleanup, caches)),
                _ => None,
            })
            .map(|(cleanup, caches)| format!("{}  {}", cleanup.repository, caches.join(", ")))
            .collect()
    };
    let groups = [
        ("Spaces to remove", cleanup.removed.clone()),
        ("Kept branches", branches::lines(&report.branches)),
        ("Caches to empty", caches(false)),
        ("Caches in use", caches(true)),
    ];
    if !outputs::any(cleanup) && groups[..3].iter().all(|(_, lines)| lines.is_empty()) {
        outln!("Nothing to clean up");
    }
    for (heading, lines) in groups {
        if lines.is_empty() {
            continue;
        }
        outln!("{heading}:");
        for line in lines {
            outln!("  {line}");
        }
    }
}

fn show_outcome(report: &Report, json: bool) {
    let cleanup = &report.cleanup;
    let palette = Palette::stdout(json);
    let mut done = cleanup
        .removed
        .iter()
        .map(|name| format!("Removed {name}"))
        .chain(
            report
                .branches
                .iter()
                .map(|kept| format!("Deleted branch {} in {}", kept.branch, kept.repository)),
        )
        .chain(
            cleanup
                .caches
                .iter()
                .filter_map(|caches| match &caches.emptying {
                    Emptying::Emptied { caches: names } => Some(format!(
                        "Emptied caches of {}: {}",
                        caches.repository,
                        names.join(", ")
                    )),
                    _ => None,
                }),
        )
        .peekable();
    if !outputs::any(cleanup) && done.peek().is_none() && cleanup.retained.is_empty() {
        outln!("Nothing to clean up");
    }
    for line in done {
        outln!("{}", palette.paint(Style::Success, line));
    }
    for caches in &cleanup.caches {
        if let Emptying::Busy { caches: names } = &caches.emptying {
            outln!(
                "Kept caches of {}: {} (an execution or seed build is running)",
                caches.repository,
                names.join(", ")
            );
        }
    }
}

fn show_kept(cleanup: &ManualCleanup) {
    if cleanup.kept.is_empty() {
        return;
    }
    outln!("Kept spaces:");
    let width = cleanup
        .kept
        .iter()
        .map(|kept| shoal_text::width(&kept.space))
        .max()
        .unwrap_or(0);
    for kept in &cleanup.kept {
        outln!("  {}  {}", shoal_text::pad(&kept.space, width), kept.reason);
    }
}

/// The worktrees holds keep, each with who holds it and why.
fn held(cleanup: &ManualCleanup, palette: Palette) -> Vec<String> {
    if cleanup.worktrees.is_empty() {
        return Vec::new();
    }
    let lines = worktree_access::listing(&cleanup.worktrees, palette).into_iter();
    std::iter::once("Worktrees kept by holds:".to_owned())
        .chain(lines.map(|line| format!("  {line}")))
        .collect()
}

#[cfg(test)]
mod tests;
