use shoal_protocol::conversion_status::{ConversionKind, ConversionStatus, ConversionWait};
use shoal_protocol::model::{CopiedFrom, Head, WorktreeAccess, WrittenWorktree};
use shoal_protocol::running_units::RunningUnit;
use shoal_protocol::sections::{Setup, SpaceFields, WorktreeFields};
use shoal_protocol::time::UnixTime;

use crate::cli::{
    commands::base,
    output::{Palette, Style},
    ui,
};

/// A row per field the space records, each with its name: the worktree's
/// first, then the space's own.
pub(super) fn rows(fields: &SpaceFields, palette: Palette, now: UnixTime) -> Vec<(String, String)> {
    let mut rows = Vec::new();
    let mut row = |name: &str, text: String| rows.push((name.to_owned(), text));
    if let Some(worktree) = &fields.worktree {
        worktree_rows(worktree, palette, now, &mut row);
    }
    if let Some(parent) = &fields.parent {
        row("parent", base::describe_space(parent));
    }
    if !fields.reads.is_empty() {
        let reads: Vec<String> = fields.reads.iter().map(WorktreeAccess::name).collect();
        row("reads", reads.join(", "));
    }
    if fields.disposable {
        row("disposable", "yes".to_owned());
    }
    if let Some(conversion) = &fields.conversion {
        row("converts", conversion_label(conversion));
    }
    for unit in &fields.running_units {
        row("runs", running_label(unit, now));
    }
    rows
}

fn worktree_rows(
    worktree: &WorktreeFields,
    palette: Palette,
    now: UnixTime,
    row: &mut impl FnMut(&str, String),
) {
    row("path", worktree.path.display().to_string());
    match &worktree.head {
        Head::Branch(branch) => row("branch", branch.to_string()),
        Head::Commit(at) => row("at", at.label()),
    }
    if let Some(copied) = &worktree.copied_from {
        row("copied from", copy_source(copied));
    }
    if let Some(base) = &worktree.base_worktree {
        row("base", base.described());
    }
    if !worktree.stacked_worktrees.is_empty() {
        let stacked: Vec<String> = (worktree.stacked_worktrees.iter())
            .map(WrittenWorktree::described)
            .collect();
        row("stacked", stacked.join("; "));
    }
    if !worktree.readers.is_empty() {
        let readers: Vec<&str> = (worktree.readers.iter())
            .map(|space| space.name.as_str())
            .collect();
        row("readers", readers.join(", "));
    }
    row("setup", setup_label(&worktree.setup));
    if let Some(job) = &worktree.job {
        row("job", ui::job_subject(job));
        row("run", job.run.url.to_string());
    }
    if let Some(sync) = &worktree.sync {
        let at = |time: UnixTime| time.local_ago(now);
        let mut text = sync.synced_at.map_or_else(|| "none".to_owned(), at);
        if let (Some(error), Some(since)) = (&sync.error, sync.failing_since) {
            let error = error.lines().next().unwrap_or_default();
            let failing = format!("failing since {}: {error}", at(since));
            text += &format!("; {}", palette.paint(Style::Warning, &failing));
        }
        row("last sync", text);
    }
    if let Some(error) = &worktree.error {
        row("error", palette.paint(Style::Error, error));
    }
}

fn conversion_label(conversion: &ConversionStatus) -> String {
    let into = match conversion.kind {
        ConversionKind::ToWorkspace => "to a worktree",
        ConversionKind::ToChat => "out of its worktree",
        ConversionKind::ToAgent => "to another agent",
        ConversionKind::ToMode => "to another mode",
        ConversionKind::ToDirectory => "to another directory",
    };
    let waits = match conversion.waits {
        Some(ConversionWait::Worktree) => "waits for its worktree",
        Some(ConversionWait::Setup) => "waits for its setup",
        Some(ConversionWait::Repair) => "waits for shoal setup to repair its setup",
        Some(ConversionWait::Turn) => "waits for the agent's turn to end",
        None => "under way",
    };
    let held = match conversion.held {
        true => ", and its agent stays stopped",
        false => "",
    };
    format!("{into}, {waits}{held}")
}

fn running_label(running: &RunningUnit, now: UnixTime) -> String {
    let mut text = format!("{} since {}", running.unit, running.started.local_ago(now));
    if let Some(waits) = &running.waits {
        text += &format!(", waiting for {waits}");
    }
    text
}

fn setup_label(setup: &Setup) -> String {
    match setup {
        Setup::Skipped => "skipped".to_owned(),
        Setup::Finished => "finished".to_owned(),
        Setup::Waiting { waits } => format!("waiting for {waits}"),
        Setup::Running => "in progress".to_owned(),
    }
}

fn copy_source(copied: &CopiedFrom) -> String {
    let workspace = match &copied.workspace {
        Some(workspace) => base::describe(workspace),
        None => "a removed workspace".to_owned(),
    };
    match copied.checkpoint {
        Some(number) => format!("{workspace} (checkpoint {number})"),
        None => workspace,
    }
}

#[cfg(test)]
mod tests;
