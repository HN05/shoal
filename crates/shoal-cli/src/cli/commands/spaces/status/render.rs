use super::StatusView;
use crate::{
    cli::{
        commands::{base, create, links, progress, resources},
        list_status::{ListStatus, ListStatusStyle},
        output::{Palette, Style},
        text::Text,
        turns, ui,
    },
    forge::activity::status::PrStatus,
    model::{Access, Completion, Head, RepositoryPart, Space, SpaceTask, WorktreeAccess},
    time::UnixTime,
};
use shoal_protocol::links::pr::RegistrationKind;
use shoal_protocol::status::{SpaceDetail, SpaceStatus, WorktreeStatus};
use shoal_selectors::Selector;

pub(super) fn render_status(view: &StatusView, json: bool) {
    out!(
        "{}",
        status_text(view, Palette::stdout(json), UnixTime::now())
    );
}

fn status_text(view: &StatusView, palette: Palette, now: UnixTime) -> String {
    let mut text = Text::default();
    let out = &mut text;
    let status = &view.status;
    match &status.space {
        SpaceDetail::Workspace(worktree) => render_workspace(out, worktree, palette, now),
        SpaceDetail::Chat { chat } => match chat.task() {
            Some(task) => return task_text(chat, task, palette),
            None => render_chat(out, chat, palette, now),
        },
    }
    render_activity(out, view, palette, now);
    progress::render_section(out, status.space.progress(), palette);
    if let Some(worktree) = status.space.worktree() {
        render_leases(out, worktree, palette);
    }
    render_assignment(out, status, palette);
    render_permissions(out, status, palette);
    render_cleanup(out, status, palette);
    render_attention(out, status);
    render_machine(out, status, palette);
    text.into_string()
}

fn render_machine(out: &mut Text, status: &SpaceStatus, palette: Palette) {
    if let Some(machine) = &status.machine {
        let note = format!(
            "Runs on machine {}, which keeps its sessions and transcripts",
            machine.name
        );
        writeln!(out, "{}", palette.paint(Style::Muted, &note));
    }
}

fn render_workspace(out: &mut Text, status: &WorktreeStatus, palette: Palette, now: UnixTime) {
    let workspace = &status.workspace;
    writeln!(
        out,
        "{}  {}",
        palette.paint(Style::Heading, &workspace.name),
        palette.workspace_state(workspace.state)
    );
    writeln!(out, "Number:        {}", Selector::from(workspace.number));
    if let Some(mode) = &workspace.mode {
        writeln!(out, "Mode:          {mode}");
    }
    writeln!(out, "Path:          {}", workspace.path.display());
    match &workspace.head {
        Head::Branch(branch) => writeln!(out, "Branch:        {branch}"),
        Head::Commit(at) => writeln!(out, "At:            {}", at.label()),
    }
    if let Some(copied) = &workspace.copied_from {
        writeln!(out, "Copied from:   {}", copy_source(copied));
    }
    base::render(out, workspace);
    create::render(out, &workspace.parent, &workspace.children);
    render_reads(out, workspace);
    if !status.readers.is_empty() {
        let readers: Vec<_> = (status.readers.iter())
            .map(|space| space.name.as_str())
            .collect();
        writeln!(out, "Readers:       {}", readers.join(", "));
    }
    let setup = match (workspace.setup_skipped, status.setup_finished) {
        (true, _) => "skipped".to_owned(),
        (false, true) => "finished".to_owned(),
        (false, false) => match &workspace.preparation_waits {
            Some(waits) => format!("waiting for {waits}"),
            None => "in progress".to_owned(),
        },
    };
    writeln!(out, "Setup:         {setup}");
    render_disposable(out, workspace.disposable);
    if let Some(job) = &workspace.job {
        writeln!(out, "Job:           {}", ui::job_subject(job));
        writeln!(out, "Run:           {}", job.run.url);
    }
    match &status.diff {
        Some(diff) => writeln!(
            out,
            "Changes:       {} file{}, +{} -{}",
            diff.files_changed,
            if diff.files_changed == 1 { "" } else { "s" },
            diff.insertions,
            diff.deletions
        ),
        None => {
            writeln!(out, "Changes:       unavailable");
            if let Some(error) = &status.diff_error {
                writeln!(out, "  {}", palette.paint(Style::Warning, error));
            }
        }
    }
    render_changed_on_both_sides(out, status, palette);
    render_sync(out, status, palette, now);
    if let Some(error) = &workspace.error {
        writeln!(out, "Error:         {}", palette.paint(Style::Error, error));
    }
    render_holds(out, &workspace.holds);
}

fn render_holds(out: &mut Text, holds: &[crate::model::SpaceHold]) {
    writeln!(out, "Holds:         {}", holds.len());
    for hold in holds {
        writeln!(
            out,
            "  {}{}",
            hold.name,
            hold.reason
                .as_deref()
                .map_or(String::new(), |r| format!(" ({r})"))
        );
    }
}

fn copy_source(copied: &crate::model::CopiedFrom) -> String {
    let workspace = match &copied.workspace {
        Some(workspace) => base::describe(workspace),
        None => "a removed workspace".to_owned(),
    };
    match copied.checkpoint {
        Some(number) => format!("{workspace} (checkpoint {number})"),
        None => workspace,
    }
}

fn render_changed_on_both_sides(out: &mut Text, status: &WorktreeStatus, palette: Palette) {
    let changed = status.changed_on_both_sides.as_ref();
    let Some(changed) = changed.filter(|changed| !changed.files.is_empty()) else {
        return;
    };
    let line = format!(
        "Changed on both sides with {}: {}",
        changed.target,
        changed.files.join(", ")
    );
    writeln!(out, "  {}", palette.paint(Style::Warning, &line));
}

fn render_chat(out: &mut Text, chat: &Space, palette: Palette, now: UnixTime) {
    let status = ListStatus::of(chat);
    writeln!(
        out,
        "{}  {}",
        palette.paint(Style::Heading, &chat.name),
        palette.paint(status.style(), status.label())
    );
    writeln!(out, "Number:        {}", Selector::from(chat.number));
    if let Some(agent) = &chat.agent {
        writeln!(out, "Agent:         {agent}");
    }
    writeln!(out, "Mode:          {}", chat.agent_mode());
    render_reads(out, chat);
    render_disposable(out, chat.disposable);
    if chat.space_state.agent.runs() {
        render_agent_state(out, chat, now);
    }
    render_sleep(out, chat.number, chat.sleep, chat.wake_at);
    render_asleep(out, chat);
    render_restart(out, chat.restart.as_ref());
    create::render(out, &chat.parent, &chat.children);
    render_holds(out, &chat.holds);
}

/// What `shoal status` shows of the space `task` holds, which has no
/// worktree, agent or work of its own to show.
fn task_text(space: &Space, task: SpaceTask, palette: Palette) -> String {
    let mut text = Text::default();
    writeln!(text, "{}", palette.paint(Style::Heading, &space.name));
    writeln!(text, "Number:        {}", Selector::from(space.number));
    writeln!(text, "Task:          {}", task.label());
    text.into_string()
}

fn render_reads<R: RepositoryPart>(out: &mut Text, space: &Space<R>) {
    let reads: Vec<String> = (space.accesses.iter())
        .filter(|access| access.access == Access::Read)
        .map(WorktreeAccess::name)
        .collect();
    if !reads.is_empty() {
        writeln!(out, "Reads:         {}", reads.join(", "));
    }
}

fn render_disposable(out: &mut Text, disposable: bool) {
    if disposable {
        writeln!(out, "Disposable:    yes");
    }
}

fn render_sync(out: &mut Text, status: &WorktreeStatus, palette: Palette, now: UnixTime) {
    let Some(sync) = &status.sync else {
        return;
    };
    let at = |time: UnixTime| time.local_ago(now);
    writeln!(
        out,
        "Last sync:     {}",
        sync.synced_at.map_or_else(|| "none".to_owned(), at)
    );
    if let (Some(error), Some(since)) = (&sync.error, sync.failing_since) {
        let error = error.lines().next().unwrap_or_default();
        let failing = format!("failing since {}: {error}", at(since));
        writeln!(out, "  {}", palette.paint(Style::Warning, &failing));
    }
}

fn render_activity(out: &mut Text, view: &StatusView, palette: Palette, now: UnixTime) {
    if let Some(worktree) = view.status.space.worktree() {
        render_processes(out, worktree, palette);
    }
    render_jobs(out, &view.status, palette);
    render_queued_agent(out, &view.status);
    render_sessions(out, view, palette);
    render_transcripts(out, view, palette);
    render_tokens(out, &view.status);
    if let Some(worktree) = view.status.space.worktree() {
        render_agent(out, worktree, now);
    }
    render_retries(out, &view.status, now);
}

fn render_sessions(out: &mut Text, view: &StatusView, palette: Palette) {
    writeln!(out, "Sessions:      {}", view.sessions.len());
    for session in &view.sessions {
        writeln!(out, "  {}", session.label());
    }
    if let Some(error) = &view.sessions_error {
        writeln!(out, "  {}", palette.paint(Style::Warning, error));
    }
}

fn render_transcripts(out: &mut Text, view: &StatusView, palette: Palette) {
    writeln!(out, "Transcripts:   {}", view.transcripts.len());
    for transcript in &view.transcripts {
        let session = &transcript.session;
        let running = if session.current { "  running" } else { "" };
        let path = match (&transcript.path, &transcript.error) {
            (Some(path), _) => path.display().to_string(),
            (None, Some(error)) => palette.paint(Style::Warning, error),
            (None, None) => "not found".to_owned(),
        };
        writeln!(
            out,
            "  {}  {}{running}  {path}",
            session.agent, session.session
        );
    }
    if let Some(error) = &view.transcripts_error {
        writeln!(out, "  {}", palette.paint(Style::Warning, error));
    }
}

fn render_tokens(out: &mut Text, status: &SpaceStatus) {
    let Some(turn) = &status.tokens else {
        writeln!(out, "Tokens:        none");
        return;
    };
    let responses = match turn.responses {
        1 => "1 response".to_owned(),
        count => format!("{count} responses"),
    };
    let model = turn.model.as_deref().unwrap_or("unknown model");
    let number = turn.number;
    writeln!(out, "Tokens:        turn {number}, {model}, {responses}");
    writeln!(out, "  {}", turns::tokens(&turn.tokens));
    let context = turns::count(turn.context);
    writeln!(out, "  {context} context, {}", turns::cache(turn));
}

fn render_processes(out: &mut Text, status: &WorktreeStatus, palette: Palette) {
    writeln!(out, "Executions:    {}", status.executions.len());
    for execution in &status.executions {
        let pid = execution
            .child
            .as_ref()
            .or(execution.wrapper.as_ref())
            .map(|identity| format!("  pid {}", identity.pid))
            .unwrap_or_default();
        writeln!(
            out,
            "  {}  {}{}",
            execution.id,
            palette.execution_state(execution.state),
            pid
        );
    }

    match &status.workspace.usage {
        Some(usage) => writeln!(
            out,
            "Usage:         {}, {} process{}",
            ui::usage_label(usage),
            usage.processes,
            if usage.processes == 1 { "" } else { "es" }
        ),
        None => writeln!(out, "Usage:         none"),
    }
    writeln!(out, "Leftovers:     {}", status.leftover_count);
    for leftover in &status.leftovers {
        writeln!(out, "  {}  {}", leftover.pid, leftover.command);
    }
    if let Some(more) = status.leftover_count.checked_sub(status.leftovers.len())
        && more > 0
    {
        writeln!(out, "  and {more} more");
    }
}

fn render_jobs(out: &mut Text, status: &SpaceStatus, palette: Palette) {
    if !status.jobs.is_empty() {
        writeln!(out, "CI jobs:       {}", status.jobs.len());
    }
    for job in &status.jobs {
        let subject = job.job.as_deref().map(ui::job_subject).unwrap_or_default();
        let usage = job.usage.as_ref().map(ui::usage_label).unwrap_or_default();
        writeln!(
            out,
            "  {}  {subject}  {}",
            palette.paint(Style::Heading, &job.name),
            palette.paint(Style::Muted, &usage)
        );
    }
    if !status.waiting_jobs.is_empty() {
        writeln!(out, "Waiting jobs:  {}", status.waiting_jobs.len());
    }
    for entry in &status.waiting_jobs {
        let subject = entry
            .job
            .as_deref()
            .map(ui::job_subject)
            .unwrap_or_default();
        let held = (entry.wait.as_ref())
            .and_then(|wait| ui::wait_label(wait, false))
            .unwrap_or_default();
        writeln!(
            out,
            "  {}  {subject}  {}",
            palette.paint(Style::Heading, &entry.name),
            palette.paint(Style::Muted, &held)
        );
    }
}

fn render_queued_agent(out: &mut Text, status: &SpaceStatus) {
    if let Some(entry) = &status.queued_agent {
        writeln!(out, "Agent queue:   {}", ui::queue_status_label(entry));
    }
}

fn render_agent(out: &mut Text, status: &WorktreeStatus, now: UnixTime) {
    let workspace = &status.workspace;
    render_agent_state(out, workspace, now);
    render_sleep(out, workspace.number, workspace.sleep, workspace.wake_at);
    render_asleep(out, workspace);
    render_restart(out, workspace.restart.as_ref());
}

fn render_retries(out: &mut Text, status: &SpaceStatus, now: UnixTime) {
    if let Some(retry) = &status.proxy_retry {
        writeln!(out, "API retry:     {}", proxy_retry_label(retry, now));
    }
    if let Some(retry) = &status.turn_retry {
        writeln!(out, "Turn retry:    {}", turn_retry_label(retry));
    }
}

/// The turn its state shows, with the prompt cache its record adds.
fn render_agent_state<W: RepositoryPart>(out: &mut Text, space: &Space<W>, now: UnixTime) {
    let turn = space.space_state.agent.turn();
    writeln!(
        out,
        "Agent state:   {}",
        turn.map_or("none", ui::agent_state_label)
    );
    let status = turn.and(space.agent_state);
    if let Some(expires_at) = status.and_then(|status| status.prompt_cache_expires_at) {
        writeln!(
            out,
            "Prompt cache:  {}",
            prompt_cache_label(expires_at, now)
        );
    }
}

fn render_sleep(
    out: &mut Text,
    number: shoal_ids::space_ids::SpaceNumber,
    sleep: Option<crate::state::Sleep>,
    wake_at: Option<UnixTime>,
) {
    if sleep.is_none() && wake_at.is_none() {
        return;
    }
    let until = match sleep {
        Some(crate::state::Sleep::Turn) => "until the next turn",
        Some(crate::state::Sleep::Manual) => &format!(
            "manual (shoal sleep {} --undo)",
            shoal_selectors::Selector::from(number)
        ),
        Some(crate::state::Sleep::Permanent) => "permanent",
        None => "awake",
    };
    match wake_at {
        Some(at) => writeln!(
            out,
            "Sleep:         {until}; timer at {}",
            at.local_minutes()
        ),
        None => writeln!(out, "Sleep:         {until}"),
    }
}

/// While its state shows its agent asleep, with the leases and the hold its
/// record adds.
fn render_asleep<W: RepositoryPart>(out: &mut Text, space: &Space<W>) {
    let asleep = (space.asleep.as_ref()).filter(|_| space.space_state.agent.asleep());
    if let Some(asleep) = asleep {
        let (label, wake) = (
            ui::asleep_label(asleep, space.sleep),
            ui::wake_now(space.number, space.sleep),
        );
        writeln!(out, "Asleep:        {label}; {wake}");
        if !asleep.keeps.is_empty() {
            let kept: Vec<String> = asleep.keeps.iter().map(kept_label).collect();
            writeln!(out, "Keeps:         {}", kept.join(", "));
        }
    }
}

fn kept_label(kept: &crate::model::KeptLease) -> String {
    let mut label = kept.kind.to_string();
    if let Some(name) = &kept.name {
        label += &format!(" {name}");
    }
    if let Some(until) = kept.until {
        label += &format!(" (until {})", until.local_minutes());
    }
    label
}

fn render_restart(out: &mut Text, restart: Option<&crate::model::AgentRestart>) {
    let Some(restart) = restart else {
        return;
    };
    let mut line = ui::restart_label(restart).to_owned();
    if restart.in_place {
        line += ", in place";
    }
    if let Some(change) = &restart.change {
        line += &format!(", with {}", change.assignments().join(" "));
    }
    writeln!(out, "Restart:       {line}");
}

fn render_leases(out: &mut Text, status: &WorktreeStatus, palette: Palette) {
    writeln!(out, "Ports:         {}", status.ports.len());
    for port in &status.ports {
        writeln!(out, "  {}={} ({})", port.name, port.port, port.env_var);
    }

    writeln!(out, "Simulators:    {}", status.simulators.len());
    for simulator in &status.simulators {
        writeln!(
            out,
            "  {}={}  {}  {}  {}",
            simulator.lease_name.as_deref().unwrap_or("default"),
            simulator.udid.as_deref().unwrap_or("pending"),
            palette.simulator_state(simulator.state),
            simulator.device,
            simulator.runtime
        );
    }

    if let Some(project) = &status.containers {
        writeln!(
            out,
            "Containers:    {}  {}  acquired by {}",
            project.project,
            project.state,
            project.acquirer.kind()
        );
    }

    writeln!(out, "Resources:     {}", status.resources.len());
    for resource in &status.resources {
        writeln!(
            out,
            "  {}/{} -> {} [{}]{}",
            resource.pool,
            resource.name,
            resource.resource,
            resource.mode,
            resources::repository_path(resource)
        );
    }
}

fn render_assignment(out: &mut Text, status: &SpaceStatus, palette: Palette) {
    for issue in &status.issues {
        writeln!(out, "Issue:         {}", issue.url);
        let looked_up = (status.issue_states.iter()).find(|state| state.url == issue.url);
        if let Some(state) = looked_up.and_then(|looked_up| looked_up.state.as_ref()) {
            writeln!(out, "  State:       {state}");
        }
        let lookup = looked_up.and_then(|looked_up| looked_up.error.as_ref());
        for error in issue.error.iter().chain(lookup) {
            writeln!(out, "  {}", palette.paint(Style::Warning, error));
        }
        for worker in &issue.workers {
            let worker = format!("Also worked by {worker}");
            writeln!(out, "  {}", palette.paint(Style::Warning, &worker));
        }
    }
    if let Some(completion) = &status.completion {
        render_completion(out, completion, palette);
    }
    render_pr_watch(out, status, palette);
    let links = status.space.links();
    render_recorded(out, "Opened:", &links.opened);
    render_recorded(out, "Related:", &links.related);
}

fn render_completion(out: &mut Text, completion: &Completion, palette: Palette) {
    let choice = if completion.cleanup {
        "cleanup requested"
    } else {
        "no cleanup requested"
    };
    let integrated = if completion.integrated {
        ", integrated elsewhere"
    } else {
        ""
    };
    writeln!(out, "Completion:    done ({choice}{integrated})");
    if let Some(summary) = &completion.summary {
        writeln!(out, "  Summary:     {summary}");
    }
    if !completion.results.is_empty() {
        let names: Vec<_> = completion
            .results
            .iter()
            .map(|result| result.name.as_str())
            .collect();
        writeln!(out, "  Results:     {}", names.join(", "));
    }
    if let Some(error) = &completion.error {
        writeln!(out, "  {}", palette.paint(Style::Warning, error));
    }
}

fn render_pr_watch(out: &mut Text, status: &SpaceStatus, palette: Palette) {
    match &status.pr_cleanup {
        Some(registration) => {
            match &registration.kind {
                RegistrationKind::Watch { urls, .. } => {
                    for url in urls {
                        writeln!(out, "PR watch:      {url}");
                        if let Some(pr) = status.prs.iter().find(|pr| pr.url == *url) {
                            render_pr(out, pr, palette);
                        }
                    }
                }
                RegistrationKind::Acknowledgement { head } => {
                    writeln!(out, "PR watch:      {head}")
                }
            }
            if let Some(error) = &registration.error {
                writeln!(out, "  {}", palette.paint(Style::Warning, error));
            }
        }
        None => writeln!(out, "PR watch:      none"),
    }
}

fn render_cleanup(out: &mut Text, status: &SpaceStatus, palette: Palette) {
    writeln!(out, "Cleanup:       {}", status.cleanup_reason);
    if let Some(at) = status.cleanup_at {
        writeln!(out, "Grace period:  ends {}", at.local_minutes());
    }
    let error = status
        .space
        .worktree()
        .and_then(|worktree| worktree.cleanup_error.as_ref());
    if let Some(error) = error {
        writeln!(
            out,
            "Auto cleanup:  {}",
            palette.paint(Style::Warning, error)
        );
    }
}

fn render_permissions(out: &mut Text, status: &SpaceStatus, palette: Palette) {
    let Some(permissions) = &status.permissions else {
        writeln!(out, "Permissions:   unavailable");
        if let Some(error) = &status.permissions_error {
            writeln!(out, "  {}", palette.paint(Style::Warning, error));
        }
        return;
    };
    writeln!(out, "Permissions:");
    for (key, value, from) in permissions.entries() {
        writeln!(out, "  {:<26}{value:<9}{from}", key.as_str());
    }
}

fn render_attention(out: &mut Text, status: &SpaceStatus) {
    let review = status.space.review();
    if review.is_empty() {
        writeln!(out, "Review:        none");
    } else {
        writeln!(out, "Review:        ready for review");
        writeln!(out, "{}", links::review_lines(review));
    }
    let latest =
        (status.space.worktree()).and_then(|worktree| worktree.workspace.latest_review.as_ref());
    if let Some(latest) = latest {
        writeln!(
            out,
            "Reviewed:      {}",
            crate::cli::ui::review_label(latest)
        );
    }
    let attention = &status.attention;
    writeln!(out, "Threads:       {} waiting", attention.waiting_threads);
    writeln!(
        out,
        "Approvals:     {} pending",
        attention.pending_approvals
    );
    writeln!(out, "Files:         {} attached", attention.attached_files);
    writeln!(
        out,
        "Notifications: {} unread",
        attention.unread_notifications
    );
}

fn render_recorded(out: &mut Text, label: &str, items: &[crate::model::LinkedItem]) {
    for item in items {
        match &item.title {
            Some(title) => writeln!(out, "{label:<15}{} {title}", item.url),
            None => writeln!(out, "{label:<15}{}", item.url),
        }
    }
}

fn render_pr(out: &mut Text, pr: &PrStatus, palette: Palette) {
    if let Some(state) = pr.state {
        let conflicts = match pr.merge_conflicts {
            Some(true) => format!(", {}", palette.paint(Style::Error, "merge conflicts")),
            Some(false) => ", no merge conflicts".into(),
            None => String::new(),
        };
        writeln!(out, "  State:       {state}{conflicts}");
    }
    if let Some(review) = pr.review {
        writeln!(out, "  Review:      {}", palette.review_state(review));
    }
    if pr.state.is_some() {
        writeln!(out, "  Checks:      {}", pr.checks.len());
    }
    for check in &pr.checks {
        writeln!(
            out,
            "    {}: {}",
            check.name,
            palette.check_result(check.result)
        );
    }
    if !pr.waiting_runs.is_empty() {
        let line = crate::item_text::waiting_runs_line(&pr.url, pr.waiting_runs.len());
        writeln!(out, "  {}", palette.paint(Style::Warning, &line));
    }
    for error in &pr.errors {
        writeln!(out, "  {}", palette.paint(Style::Warning, error));
    }
}

fn proxy_retry_label(retry: &shoal_protocol::executions::ProxyRetry, now: UnixTime) -> String {
    format!(
        "{} (attempt {} failed), next attempt in {}s",
        retry.failure.describe(),
        retry.attempt,
        retry.next_at.duration_since(now).as_secs()
    )
}

fn prompt_cache_label(expires_at: UnixTime, now: UnixTime) -> String {
    let at = expires_at.local_minutes();
    if expires_at > now {
        format!("expires at {at}")
    } else {
        format!("expired at {at}")
    }
}

fn turn_retry_label(retry: &shoal_protocol::executions::TurnRetry) -> String {
    let (failure, attempt) = (retry.failure.describe(), retry.attempt);
    if retry.delivered {
        format!("{failure} (attempt {attempt}), agent asked to continue")
    } else {
        let due = retry.due_at.local_minutes();
        format!("{failure} (attempt {attempt}) at {due}")
    }
}

#[cfg(test)]
mod tests;
