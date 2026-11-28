//! How text shows a space's status.
use super::StatusView;
use crate::{
    cli::{
        commands::{base, ci, create, links, progress, resources},
        list_status::{ListStatus, ListStatusStyle},
        output::{Palette, Style},
        ui,
    },
    forge::activity::status::PrStatus,
    model::{AgentStatus, Completion, Head, Space},
};
use shoal_protocol::links::pr::RegistrationKind;
use shoal_protocol::status::{SpaceDetail, SpaceStatus, WorktreeStatus};

pub(super) fn render_status(view: &StatusView, json: bool) {
    let palette = Palette::stdout(json);
    let status = &view.status;
    match &status.space {
        SpaceDetail::Workspace(worktree) => render_workspace(worktree, palette),
        SpaceDetail::Chat { chat } => render_chat(chat, palette),
    }
    render_activity(view, palette);
    progress::render_section(status.space.progress(), palette);
    if let Some(worktree) = status.space.worktree() {
        render_leases(worktree, palette);
    }
    render_assignment(status, palette);
    render_permissions(status, palette);
    render_cleanup(status, palette);
    render_attention(status);
    if let Some(machine) = &status.machine {
        let note = format!(
            "Runs on machine {}, which keeps its sessions and transcripts",
            machine.name
        );
        outln!("{}", palette.paint(Style::Muted, &note));
    }
}

fn render_workspace(status: &WorktreeStatus, palette: Palette) {
    let workspace = &status.workspace;
    outln!(
        "{}  {}",
        palette.paint(Style::Heading, &workspace.name),
        palette.workspace_state(workspace.state)
    );
    outln!("Number:        {}", workspace.number);
    if let Some(mode) = &workspace.mode {
        outln!("Mode:          {mode}");
    }
    outln!("Path:          {}", workspace.path.display());
    match &workspace.head {
        Head::Branch(branch) => outln!("Branch:        {branch}"),
        Head::Commit(at) => outln!("At:            {}", at.label()),
    }
    if let Some(copied) = &workspace.copied_from {
        outln!("Copied from:   {}", copy_source(copied));
    }
    base::render(workspace);
    create::render(&workspace.parent, &workspace.children);
    if !status.chats.is_empty() {
        let chats: Vec<_> = status.chats.iter().map(|chat| chat.name.as_str()).collect();
        outln!("Chats:         {}", chats.join(", "));
    }
    let setup = match (workspace.setup_skipped, status.setup_finished) {
        (true, _) => "skipped".to_owned(),
        (false, true) => "finished".to_owned(),
        (false, false) => match &workspace.preparation_waits {
            Some(waits) => format!("waiting for {waits}"),
            None => "in progress".to_owned(),
        },
    };
    outln!("Setup:         {setup}");
    if workspace.disposable {
        outln!("Disposable:    yes");
    }
    if let Some(job) = &workspace.job {
        outln!("Job:           {}", ui::job_subject(job));
        outln!("Run:           {}", job.run.url);
    }
    match &status.diff {
        Some(diff) => outln!(
            "Changes:       {} file{}, +{} -{}",
            diff.files_changed,
            if diff.files_changed == 1 { "" } else { "s" },
            diff.insertions,
            diff.deletions
        ),
        None => {
            outln!("Changes:       unavailable");
            if let Some(error) = &status.diff_error {
                outln!("  {}", palette.paint(Style::Warning, error));
            }
        }
    }
    render_changed_on_both_sides(status, palette);
    render_sync(status, palette);
    if let Some(error) = &workspace.error {
        outln!("Error:         {}", palette.paint(Style::Error, error));
    }
    render_holds(&workspace.holds);
}

fn render_holds(holds: &[crate::model::SpaceHold]) {
    outln!("Holds:         {}", holds.len());
    for hold in holds {
        outln!(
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

fn render_changed_on_both_sides(status: &WorktreeStatus, palette: Palette) {
    let changed = status.changed_on_both_sides.as_ref();
    let Some(changed) = changed.filter(|changed| !changed.files.is_empty()) else {
        return;
    };
    let line = format!(
        "Changed on both sides with {}: {}",
        changed.target,
        changed.files.join(", ")
    );
    outln!("  {}", palette.paint(Style::Warning, &line));
}

fn render_chat(chat: &Space, palette: Palette) {
    let status = ListStatus::of_chat(chat);
    outln!(
        "{}  {}",
        palette.paint(Style::Heading, &chat.name),
        palette.paint(status.style(), status.label())
    );
    outln!("Number:        {}", chat.number);
    if let Some(agent) = &chat.agent {
        outln!("Agent:         {agent}");
    }
    outln!("Mode:          {}", chat.agent_mode());
    if let Some(workspace) = chat.workdir.workspace() {
        outln!("Workspace:     {}", workspace.name);
    }
    if chat.running {
        render_agent_state(chat.agent_state);
    }
    render_sleep(chat.sleep, chat.wake_at);
    render_asleep(chat.asleep.as_ref(), chat.number);
    render_restart(chat.restart.as_ref());
    create::render(&chat.parent, &chat.children);
    render_holds(&chat.holds);
}

fn render_sync(status: &WorktreeStatus, palette: Palette) {
    let Some(sync) = &status.sync else {
        return;
    };
    let now = crate::time::UnixTime::now();
    let at = |time: crate::time::UnixTime| time.local_ago(now);
    outln!(
        "Last sync:     {}",
        sync.synced_at.map_or_else(|| "none".to_owned(), at)
    );
    if let (Some(error), Some(since)) = (&sync.error, sync.failing_since) {
        let error = error.lines().next().unwrap_or_default();
        let failing = format!("failing since {}: {error}", at(since));
        outln!("  {}", palette.paint(Style::Warning, &failing));
    }
}

fn render_activity(view: &StatusView, palette: Palette) {
    if let Some(worktree) = view.status.space.worktree() {
        render_processes(worktree, palette);
    }
    render_jobs(&view.status, palette);
    render_sessions(view, palette);
    render_transcripts(view, palette);
    if let Some(worktree) = view.status.space.worktree() {
        render_agent(worktree);
    }
    render_retries(&view.status);
}

fn render_sessions(view: &StatusView, palette: Palette) {
    outln!("Sessions:      {}", view.sessions.len());
    for session in &view.sessions {
        outln!("  {}", session.label());
    }
    if let Some(error) = &view.sessions_error {
        outln!("  {}", palette.paint(Style::Warning, error));
    }
}

fn render_transcripts(view: &StatusView, palette: Palette) {
    outln!("Transcripts:   {}", view.transcripts.len());
    for transcript in &view.transcripts {
        let session = &transcript.session;
        let running = if session.current { "  running" } else { "" };
        let path = match (&transcript.path, &transcript.error) {
            (Some(path), _) => path.display().to_string(),
            (None, Some(error)) => palette.paint(Style::Warning, error),
            (None, None) => "not found".to_owned(),
        };
        outln!("  {}  {}{running}  {path}", session.agent, session.session);
    }
    if let Some(error) = &view.transcripts_error {
        outln!("  {}", palette.paint(Style::Warning, error));
    }
}

fn render_processes(status: &WorktreeStatus, palette: Palette) {
    outln!("Executions:    {}", status.executions.len());
    for execution in &status.executions {
        let pid = execution
            .child
            .as_ref()
            .or(execution.wrapper.as_ref())
            .map(|identity| format!("  pid {}", identity.pid))
            .unwrap_or_default();
        outln!(
            "  {}  {}{}",
            execution.id,
            palette.execution_state(execution.state),
            pid
        );
    }

    match &status.workspace.usage {
        Some(usage) => outln!(
            "Usage:         {}, {} process{}",
            ui::usage_label(usage),
            usage.processes,
            if usage.processes == 1 { "" } else { "es" }
        ),
        None => outln!("Usage:         none"),
    }
    outln!("Leftovers:     {}", status.leftover_count);
    for leftover in &status.leftovers {
        outln!("  {}  {}", leftover.pid, leftover.command);
    }
    if let Some(more) = status.leftover_count.checked_sub(status.leftovers.len())
        && more > 0
    {
        outln!("  and {more} more");
    }
}

fn render_jobs(status: &SpaceStatus, palette: Palette) {
    if !status.jobs.is_empty() {
        outln!("CI jobs:       {}", status.jobs.len());
    }
    for job in &status.jobs {
        let subject = job.job.as_deref().map(ui::job_subject).unwrap_or_default();
        let usage = job.usage.as_ref().map(ui::usage_label).unwrap_or_default();
        outln!(
            "  {}  {subject}  {}",
            palette.paint(Style::Heading, &job.name),
            palette.paint(Style::Muted, &usage)
        );
    }
    if !status.waiting_jobs.is_empty() {
        outln!("Waiting jobs:  {}", status.waiting_jobs.len());
    }
    for entry in &status.waiting_jobs {
        let subject = entry
            .job
            .as_deref()
            .map(ui::job_subject)
            .unwrap_or_default();
        let held = entry
            .held_by
            .as_ref()
            .map(|held| format!("held by {}", ui::held_by_label(held)))
            .unwrap_or_default();
        outln!(
            "  {}  {subject}  {}",
            palette.paint(Style::Heading, &entry.name),
            palette.paint(Style::Muted, &held)
        );
    }
}

fn render_agent(status: &WorktreeStatus) {
    render_agent_state(status.workspace.agent_state);
    render_sleep(status.workspace.sleep, status.workspace.wake_at);
    render_asleep(status.workspace.asleep.as_ref(), status.workspace.number);
    render_restart(status.workspace.restart.as_ref());
}

fn render_retries(status: &SpaceStatus) {
    if let Some(retry) = &status.proxy_retry {
        outln!("API retry:     {}", proxy_retry_label(retry));
    }
    if let Some(retry) = &status.turn_retry {
        outln!("Turn retry:    {}", turn_retry_label(retry));
    }
}

fn render_agent_state(agent_state: Option<AgentStatus>) {
    outln!(
        "Agent state:   {}",
        agent_state.map_or("none", |status| { ui::agent_state_label(status.state) })
    );
    if let Some(expires_at) = agent_state.and_then(|status| status.prompt_cache_expires_at) {
        outln!("Prompt cache:  {}", prompt_cache_label(expires_at));
    }
}

fn render_sleep(sleep: Option<crate::state::Sleep>, wake_at: Option<crate::time::UnixTime>) {
    if sleep.is_none() && wake_at.is_none() {
        return;
    }
    let until = match sleep {
        Some(crate::state::Sleep::Turn) => "until the next turn",
        Some(crate::state::Sleep::Permanent) => "permanent",
        None => "awake",
    };
    match wake_at {
        Some(at) => outln!("Sleep:         {until}; timer at {}", at.local_minutes()),
        None => outln!("Sleep:         {until}"),
    }
}

fn render_asleep(asleep: Option<&crate::model::Asleep>, number: shoal_ids::space_ids::SpaceNumber) {
    if let Some(asleep) = asleep {
        let (label, wake) = (ui::asleep_label(asleep), ui::wake_now(number));
        outln!("Asleep:        {label}; {wake}");
        if !asleep.keeps.is_empty() {
            let kept: Vec<String> = asleep.keeps.iter().map(kept_label).collect();
            outln!("Keeps:         {}", kept.join(", "));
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

fn render_restart(restart: Option<&crate::model::AgentRestart>) {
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
    outln!("Restart:       {line}");
}

fn render_leases(status: &WorktreeStatus, palette: Palette) {
    outln!("Ports:         {}", status.ports.len());
    for port in &status.ports {
        outln!("  {}={} ({})", port.name, port.port, port.env_var);
    }

    outln!("Simulators:    {}", status.simulators.len());
    for simulator in &status.simulators {
        outln!(
            "  {}={}  {}  {}  {}",
            simulator.lease_name.as_deref().unwrap_or("default"),
            simulator.udid.as_deref().unwrap_or("pending"),
            palette.simulator_state(simulator.state),
            simulator.device,
            simulator.runtime
        );
    }

    if let Some(project) = &status.containers {
        outln!(
            "Containers:    {}  {}  acquired by {}",
            project.project,
            project.state,
            project.acquirer.kind()
        );
    }

    outln!("Resources:     {}", status.resources.len());
    for resource in &status.resources {
        outln!(
            "  {}/{} -> {} [{}]{}",
            resource.pool,
            resource.name,
            resource.resource,
            resource.mode,
            resources::repository_path(resource)
        );
    }
}

fn render_assignment(status: &SpaceStatus, palette: Palette) {
    for issue in &status.issues {
        outln!("Issue:         {}", issue.url);
        let looked_up = (status.issue_states.iter()).find(|state| state.url == issue.url);
        if let Some(state) = looked_up.and_then(|looked_up| looked_up.state.as_ref()) {
            outln!("  State:       {state}");
        }
        let lookup = looked_up.and_then(|looked_up| looked_up.error.as_ref());
        for error in issue.error.iter().chain(lookup) {
            outln!("  {}", palette.paint(Style::Warning, error));
        }
        for worker in &issue.workers {
            let worker = format!("Also worked by {worker}");
            outln!("  {}", palette.paint(Style::Warning, &worker));
        }
    }
    if let Some(completion) = &status.completion {
        render_completion(completion, palette);
    }
    render_pr_watch(status, palette);
    let links = status.space.links();
    render_recorded("Opened:", &links.opened);
    render_recorded("Related:", &links.related);
}

fn render_completion(completion: &Completion, palette: Palette) {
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
    outln!("Completion:    done ({choice}{integrated})");
    if let Some(summary) = &completion.summary {
        outln!("  Summary:     {summary}");
    }
    if !completion.results.is_empty() {
        let names: Vec<_> = completion
            .results
            .iter()
            .map(|result| result.name.as_str())
            .collect();
        outln!("  Results:     {}", names.join(", "));
    }
    if let Some(error) = &completion.error {
        outln!("  {}", palette.paint(Style::Warning, error));
    }
}

fn render_pr_watch(status: &SpaceStatus, palette: Palette) {
    match &status.pr_cleanup {
        Some(registration) => {
            match &registration.kind {
                RegistrationKind::Watch { urls, .. } => {
                    for url in urls {
                        outln!("PR watch:      {url}");
                        if let Some(pr) = status.prs.iter().find(|pr| pr.url == *url) {
                            render_pr(pr, palette);
                        }
                    }
                }
                RegistrationKind::Acknowledgement { head } => outln!("PR watch:      {head}"),
            }
            if let Some(error) = &registration.error {
                outln!("  {}", palette.paint(Style::Warning, error));
            }
        }
        None => outln!("PR watch:      none"),
    }
}

fn render_cleanup(status: &SpaceStatus, palette: Palette) {
    outln!("Cleanup:       {}", status.cleanup_reason);
    if let Some(at) = status.cleanup_at {
        outln!("Grace period:  ends {}", at.local_minutes());
    }
    let error = status
        .space
        .worktree()
        .and_then(|worktree| worktree.cleanup_error.as_ref());
    if let Some(error) = error {
        outln!("Auto cleanup:  {}", palette.paint(Style::Warning, error));
    }
}

fn render_permissions(status: &SpaceStatus, palette: Palette) {
    let Some(permissions) = &status.permissions else {
        outln!("Permissions:   unavailable");
        if let Some(error) = &status.permissions_error {
            outln!("  {}", palette.paint(Style::Warning, error));
        }
        return;
    };
    outln!("Permissions:");
    for (key, value, from) in permissions.entries() {
        outln!("  {:<26}{value:<9}{from}", key.as_str());
    }
}

fn render_attention(status: &SpaceStatus) {
    let review = status.space.review();
    if review.is_empty() {
        outln!("Review:        none");
    } else {
        outln!("Review:        ready for review");
        outln!("{}", links::review_lines(review, status.space.kind()));
    }
    let attention = &status.attention;
    outln!("Threads:       {} waiting", attention.waiting_threads);
    outln!("Approvals:     {} pending", attention.pending_approvals);
    outln!("Files:         {} attached", attention.attached_files);
    outln!("Notifications: {} unread", attention.unread_notifications);
}

fn render_recorded(label: &str, items: &[crate::model::LinkedItem]) {
    for item in items {
        match &item.title {
            Some(title) => outln!("{label:<15}{} {title}", item.url),
            None => outln!("{label:<15}{}", item.url),
        }
    }
}

fn render_pr(pr: &PrStatus, palette: Palette) {
    if let Some(state) = pr.state {
        let conflicts = match pr.merge_conflicts {
            Some(true) => format!(", {}", palette.paint(Style::Error, "merge conflicts")),
            Some(false) => ", no merge conflicts".into(),
            None => String::new(),
        };
        outln!("  State:       {state}{conflicts}");
    }
    if let Some(review) = pr.review {
        outln!("  Review:      {}", palette.review_state(review));
    }
    if pr.state.is_some() {
        outln!("  Checks:      {}", pr.checks.len());
    }
    for check in &pr.checks {
        outln!("    {}: {}", check.name, palette.check_result(check.result));
    }
    if !pr.waiting_runs.is_empty() {
        let line = ci::waiting_runs_line(&pr.url, pr.waiting_runs.len());
        outln!("  {}", palette.paint(Style::Warning, &line));
    }
    for error in &pr.errors {
        outln!("  {}", palette.paint(Style::Warning, error));
    }
}

fn proxy_retry_label(retry: &shoal_protocol::executions::ProxyRetry) -> String {
    let now = crate::time::UnixTime::now();
    format!(
        "{} (attempt {} failed), next attempt in {}s",
        retry.failure.describe(),
        retry.attempt,
        retry.next_at.duration_since(now).as_secs()
    )
}

fn prompt_cache_label(expires_at: crate::time::UnixTime) -> String {
    let now = crate::time::UnixTime::now();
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
