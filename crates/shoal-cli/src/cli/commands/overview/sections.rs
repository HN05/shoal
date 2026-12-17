use shoal_protocol::forge::activity::view::ListedCommits;
use shoal_protocol::forge::ci::run_view::RunJob;
use shoal_protocol::forge::conventions::labels::LabelSource;
use shoal_protocol::links::pr::{Registration, RegistrationKind};
use shoal_protocol::model::Completion;
use shoal_protocol::sections::{
    Cleanup, Content, DiffPage, Leases, MachineUsage, SpaceUsage, StepBlocker,
};
use shoal_protocol::time::UnixTime;

use crate::cli::output::{Palette, Style};
use crate::cli::ui;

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
        Content::Session(sessions) => (sessions.sessions.sessions.iter())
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
        Content::Diff(page) => diff_lines(page),
        Content::ThreadDiff { diffs } => super::super::edits::diff_lines(diffs, palette),
        Content::Code { references } => (references.iter())
            .flat_map(|reference| {
                let place = [reference.latest.to_string()];
                place
                    .into_iter()
                    .chain(reference.snippet.iter().flat_map(|snippet| {
                        snippet
                            .lines()
                            .map(|line| format!("  {line}"))
                            .collect::<Vec<_>>()
                    }))
            })
            .collect(),
        Content::Config {
            global,
            repository,
            worktree,
        } => {
            let global = std::iter::once(format!("global      {}", global.display()));
            let repository =
                (repository.iter()).map(|path| format!("repository  {}", path.display()));
            let worktree = (worktree.iter()).map(|path| format!("worktree    {}", path.display()));
            global.chain(repository).chain(worktree).collect()
        }
        Content::MachineUsage(usage) => machine_usage_lines(usage, palette),
        Content::Queue { entries } => (entries.iter())
            .map(|entry| {
                format!(
                    "{}  {}  {}  {}",
                    entry.id, entry.name, entry.agent, entry.kind
                )
            })
            .collect(),
        Content::MachineLease(leases) => (leases.simulators.iter())
            .map(|sim| format!("simulator {} {}", sim.device, sim.runtime))
            .collect(),
        Content::Label { labels } => (labels.iter())
            .map(|label| {
                let inherited = match label.source {
                    LabelSource::Repository => "",
                    LabelSource::Inherited => " (inherited)",
                };
                format!("{}{inherited}  {}", label.name, label.description)
                    .trim_end()
                    .to_owned()
            })
            .collect(),
        Content::Branch { branches } => (branches.iter())
            .map(|listed| {
                let protected = if listed.branch.protected {
                    "  protected"
                } else {
                    ""
                };
                format!(
                    "{}  {}{protected}",
                    listed.branch.name,
                    short(listed.branch.head.as_str())
                )
            })
            .collect(),
        Content::Commit(listed) => commit_lines(listed),
        Content::Job { jobs } => (jobs.iter())
            .map(|job| {
                let result = job
                    .result
                    .map(|result| format!(" ({result})"))
                    .unwrap_or_default();
                format!("{}  {}{result}", job.name, job.state)
            })
            .collect(),
        Content::RunLog { logs } => (logs.iter())
            .flat_map(|log| {
                let log = crate::item_text::check_log(log);
                log.lines().map(str::to_owned).collect::<Vec<_>>()
            })
            .collect(),
        Content::RunUsage { jobs } => jobs.iter().map(job_time).collect(),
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

fn diff_lines(page: &DiffPage) -> Vec<String> {
    let mut lines: Vec<String> = (page.files.iter())
        .flat_map(|file| file.patch.lines().map(str::to_owned))
        .collect();
    if let Some(next) = &page.next {
        lines.push(format!(
            "{} of {} files shown; more with --after {}",
            page.files.len(),
            page.total,
            crate::shell::quote(&[next])
        ));
    }
    lines
}

fn commit_lines(listed: &ListedCommits) -> Vec<String> {
    let commits = (listed.commits.iter())
        .map(|commit| format!("{}  {}", short(commit.id.as_str()), commit.subject));
    let limit = (listed.limit.iter())
        .map(|limit| format!("The forge lists at most {limit} commits; the PR may have more."));
    commits.chain(limit).collect()
}

fn machine_usage_lines(usage: &MachineUsage, palette: Palette) -> Vec<String> {
    let mut lines = vec![match usage.online {
        true => "online".to_owned(),
        false => palette.paint(Style::Muted, "offline"),
    }];
    let Some(capacity) = &usage.capacity else {
        return lines;
    };
    if let Some(bytes) = capacity.memory_free {
        lines.push(format!(
            "{} of memory free for new work",
            crate::cli::ui::size_label(bytes)
        ));
    }
    lines.push(format!(
        "{} heavy agents may start now",
        capacity.heavy_free
    ));
    if capacity.paused.is_some() {
        lines.push(palette.paint(Style::Warning, "paused"));
    }
    lines
}

/// How long a job ran, from the times its forge gave.
fn job_time(job: &RunJob) -> String {
    let parse = |time: &Option<String>| time.as_deref().and_then(UnixTime::from_rfc3339);
    match (parse(&job.started_at), parse(&job.finished_at)) {
        (Some(started), Some(finished)) => {
            let took = finished.duration_since(started);
            format!("{}  {}s", job.name, took.as_secs())
        }
        (Some(started), None) => format!("{}  running since {}", job.name, started.local_minutes()),
        _ => format!("{}  {}", job.name, job.state),
    }
}

fn short(sha: &str) -> &str {
    sha.get(..10).unwrap_or(sha)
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
    let resources = (leases.resources.iter()).map(|lease| {
        let repository = super::super::resources::repository_path(lease);
        format!(
            "resource {} {} ({}){repository}",
            lease.pool, lease.name, lease.mode
        )
    });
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
        lines.extend(turn_lines(turn));
    }
    lines.extend(usage.jobs.iter().map(|job| {
        let subject = job.job.as_deref().map(ui::job_subject).unwrap_or_default();
        let used = job.usage.as_ref().map(ui::usage_label).unwrap_or_default();
        format!("job {}  {subject}  {used}", job.name)
            .trim_end()
            .to_owned()
    }));
    lines.extend(usage.waiting_jobs.iter().map(|entry| {
        let subject = entry
            .job
            .as_deref()
            .map(ui::job_subject)
            .unwrap_or_default();
        let held = (entry.wait.as_ref())
            .and_then(|wait| ui::wait_label(wait, false))
            .unwrap_or_default();
        format!("waiting job {}  {subject}  {held}", entry.name)
            .trim_end()
            .to_owned()
    }));
    lines
}

/// The latest turn by its place in its session, then its tokens and the
/// context of its last response.
fn turn_lines(turn: &shoal_protocol::usage::Turn) -> [String; 3] {
    use crate::cli::turns;
    let responses = match turn.responses {
        1 => "1 response".to_owned(),
        count => format!("{count} responses"),
    };
    let model = turn.model.as_deref().unwrap_or("unknown model");
    [
        format!("latest turn: turn {}, {model}, {responses}", turn.number),
        format!("tokens: {}", turns::tokens(&turn.tokens)),
        format!(
            "context: {}, {}",
            turns::count(turn.context),
            turns::cache(turn)
        ),
    ]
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
    if let Some(completion) = &cleanup.completion {
        lines.extend(completion_lines(completion, palette));
    }
    if let Some(watch) = &cleanup.pr_watch {
        lines.extend(pr_watch_lines(watch, palette));
    }
    if let Some(error) = &cleanup.error {
        lines.push(palette.paint(Style::Error, format!("cleanup failed: {error}")));
    }
    lines
}

/// What `shoal done` recorded: whether it asked for cleanup, its summary,
/// the files it handed back and why its cleanup failed.
fn completion_lines(completion: &Completion, palette: Palette) -> Vec<String> {
    let choice = match completion.cleanup {
        true => "cleanup requested",
        false => "no cleanup requested",
    };
    let integrated = match completion.integrated {
        true => ", integrated elsewhere",
        false => "",
    };
    let mut lines = vec![format!("done ({choice}{integrated})")];
    lines.extend((completion.summary.iter()).map(|summary| format!("summary: {summary}")));
    if !completion.results.is_empty() {
        let names: Vec<&str> = (completion.results.iter())
            .map(|result| result.name.as_str())
            .collect();
        lines.push(format!("results: {}", names.join(", ")));
    }
    lines.extend(
        (completion.error.iter())
            .map(|error| palette.paint(Style::Warning, format!("completion failed: {error}"))),
    );
    lines
}

fn pr_watch_lines(watch: &Registration, palette: Palette) -> Vec<String> {
    let mut lines: Vec<String> = match &watch.kind {
        RegistrationKind::Watch { urls, .. } => (urls.iter())
            .map(|url| format!("PR watch: {url}"))
            .collect(),
        RegistrationKind::Acknowledgement { head } => vec![format!("PR watch: {head}")],
    };
    if let Some(error) = &watch.error {
        lines.push(palette.paint(Style::Warning, format!("PR watch failed: {error}")));
    }
    lines
}

#[cfg(test)]
mod tests;
