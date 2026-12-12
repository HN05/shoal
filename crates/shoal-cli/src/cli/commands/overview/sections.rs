use shoal_protocol::sections::{Cleanup, Content, Leases, SpaceUsage, StepBlocker};

use crate::cli::output::{Palette, Style};

/// The lines a section shows, or a line saying it holds nothing.
pub(super) fn lines(content: &Content, palette: Palette) -> Vec<String> {
    let lines = match content {
        Content::Progress { progress } => progress_lines(progress.as_ref(), palette),
        Content::Blocker { blockers } => blockers.iter().map(blocker_line).collect(),
        Content::Log { entries } => (entries.iter())
            .map(|entry| super::super::log::entry_line(entry, palette))
            .collect(),
        Content::Conflict { check } => match check {
            Some(check) => conflict_lines(check, palette),
            None => Vec::new(),
        },
        Content::Edit { edits } => super::super::edits::rows(edits, palette),
        Content::Checkpoint { checkpoints } => (checkpoints.iter())
            .map(|checkpoint| {
                let name = checkpoint.name.as_deref().unwrap_or_default();
                format!("{}  {}  {name}", checkpoint.number, checkpoint.cause)
                    .trim_end()
                    .to_owned()
            })
            .collect(),
        Content::File { files } => (files.iter())
            .map(|file| format!("{}  {}  {} bytes", file.id, file.name, file.bytes))
            .collect(),
        Content::AlertFile { files } => files.iter().map(|file| file.name.clone()).collect(),
        Content::Lease(leases) => lease_lines(leases),
        Content::Session { sessions } => (sessions.sessions.iter())
            .map(|session| {
                let current = if session.current { "  current" } else { "" };
                format!("{}  {}{current}", session.agent, session.session)
            })
            .collect(),
        Content::Usage(usage) => usage_lines(usage),
        Content::Permission { permissions, error } => match (permissions, error) {
            (_, Some(error)) => vec![palette.paint(Style::Warning, format!("unread: {error}"))],
            (Some(permissions), None) => permission_lines(permissions),
            (None, None) => Vec::new(),
        },
        Content::Cleanup(cleanup) => cleanup_lines(cleanup, palette),
    };
    match lines.is_empty() {
        true => vec![format!("No {}.", content.section())],
        false => lines,
    }
}

fn progress_lines(
    progress: Option<&shoal_protocol::progress::Progress>,
    palette: Palette,
) -> Vec<String> {
    (progress.into_iter())
        .flat_map(|progress| super::super::progress::lines(progress, palette))
        .collect()
}

fn blocker_line(blocker: &StepBlocker) -> String {
    let cause = blocker.blocker.cause();
    let line = match &blocker.step {
        Some(step) => format!("{cause} blocks step {step}: {}", blocker.blocker.reason),
        None => format!("{cause}: {}", blocker.blocker.reason),
    };
    match &blocker.blocker.lookup_failed {
        Some(error) => format!("{line} (lookup failed: {error})"),
        None => line,
    }
}

fn conflict_lines(check: &shoal_protocol::model::ConflictCheck, palette: Palette) -> Vec<String> {
    let conflicting = (check.files.iter()).map(|file| {
        palette.paint(
            Style::Error,
            format!("{file}  conflicts with {}", check.target),
        )
    });
    let both =
        (check.changed_on_both_sides.iter()).map(|file| format!("{file}  changed on both sides"));
    conflicting.chain(both).collect()
}

fn lease_lines(leases: &Leases) -> Vec<String> {
    let holds = leases.holds.iter().map(|hold| match &hold.reason {
        Some(reason) => format!("hold {}: {reason}", hold.name),
        None => format!("hold {}", hold.name),
    });
    let ports = (leases.ports.iter())
        .map(|port| format!("port {} {} as {}", port.name, port.port, port.env_var));
    let resources = (leases.resources.iter())
        .map(|lease| format!("resource {} {} ({})", lease.pool, lease.name, lease.mode));
    let simulators =
        (leases.simulators.iter()).map(|sim| format!("simulator {} {}", sim.device, sim.runtime));
    let containers = leases.containers.iter().map(|_| "containers".to_owned());
    (holds
        .chain(ports)
        .chain(resources)
        .chain(simulators)
        .chain(containers))
    .collect()
}

fn usage_lines(usage: &SpaceUsage) -> Vec<String> {
    let executions = (usage.executions.iter()).map(|execution| {
        let agent =
            (execution.agent.as_ref()).map_or_else(|| "command".to_owned(), ToString::to_string);
        format!("{}  {agent}  {}", execution.id, execution.state)
    });
    let leftovers = (usage.leftovers.iter())
        .map(|leftover| format!("left running: {}  {}", leftover.pid, leftover.command));
    let mut lines: Vec<String> = executions.chain(leftovers).collect();
    let unlisted = usage.leftover_count.saturating_sub(usage.leftovers.len());
    if unlisted > 0 {
        lines.push(format!("and {unlisted} more processes left running"));
    }
    if let Some(turn) = &usage.tokens {
        lines.push(format!("latest turn: {}", crate::cli::turns::line(turn)));
    }
    lines
}

fn permission_lines(permissions: &shoal_protocol::config::permissions::Permissions) -> Vec<String> {
    (permissions.entries())
        .map(|(key, value, from)| format!("{:<26}{value:<9}{from}", key.as_str()))
        .collect()
}

fn cleanup_lines(cleanup: &Cleanup, palette: Palette) -> Vec<String> {
    let mut lines = vec![format!("kept: {}", cleanup.reason)];
    if let Some(at) = cleanup.at {
        lines.push(format!("grace period ends at {}", at.local_minutes()));
    }
    if cleanup.completion.is_some() {
        lines.push("done".to_owned());
    }
    if let Some(error) = &cleanup.error {
        lines.push(palette.paint(Style::Error, format!("cleanup failed: {error}")));
    }
    lines
}

#[cfg(test)]
mod tests;
