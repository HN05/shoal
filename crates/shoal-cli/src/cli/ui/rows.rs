//! The aligned rows pickers and lists show, with their status cells.
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use std::{
    collections::{HashMap, HashSet},
    path::Path,
    time::Duration,
};

use super::Entries;

mod found;
mod machines;
mod remote;
mod statuses;
mod tree;

pub use found::found_lines;
pub(in crate::cli::ui) use found::judged_found_lines;
pub use machines::Machines;
pub use remote::{judged_remote_rows, remote_rows};
pub use statuses::Statuses;
pub use tree::{Elsewhere, Listing, space_tree_rows};

use anyhow::Result;
use futures_util::future::join_all;

use crate::client::output::queue::blocked_by;
pub use crate::client::output::queue::{estimate_label, held_by_label, size_label};
use crate::{
    cli::{
        list_status::{ListStatus, ListStatusStyle},
        output::{Palette, Style},
    },
    config::modes::ModeName,
    model::{
        AgentRestart, Asleep, MachineEntry, PreparationWait, QueueEntry, Queues, Repository,
        ReviewMark, Space, Workspace, WorkspaceUsage,
    },
    state::{AgentState, QueueKind, QueueState},
};
use shoal_protocol::{
    model::PooledEntry,
    progress::Progress,
    rank::{Dependency, First, InheritedRank, QueueRank, SharedArea, Tier},
};

/// `items` joined by `separator` into lines no wider than `width`, where
/// one item fits; no limit keeps one line.
pub fn wrapped(items: &[String], separator: &str, width: Option<usize>) -> String {
    let mut lines: Vec<String> = Vec::new();
    for item in items {
        match lines.last_mut() {
            Some(line)
                if width.is_none_or(|width| {
                    shoal_text::width(line) + shoal_text::width(separator) + shoal_text::width(item)
                        <= width
                }) =>
            {
                line.push_str(separator);
                line.push_str(item);
            }
            _ => lines.push(item.clone()),
        }
    }
    lines.join("\n")
}

pub fn agent_state_label(state: AgentState) -> &'static str {
    ListStatus::agent(state).label()
}

pub(super) fn status_cell(status: ListStatus) -> Cell {
    (status.label().into(), Some(status.style()))
}

/// The chat's status with the places of `entries`, the entries queued in
/// it, such as a waiting seed build's in its task space, followed by when
/// its agent restarts for the restart the daemon recorded.
fn chat_status_cell(chat: &Space, status: ListStatus, entries: &[&QueueEntry]) -> Cell {
    let (label, style) = statuses::place_cell(status, entries);
    match &chat.restart {
        Some(restart) => (format!("{label}, {}", restart_label(restart)), style),
        None => (label, style),
    }
}

/// The workspace's status, with the places of `entries`, the agents queued
/// in it, and what its preparation waits for besides their blockers,
/// followed by its latest review's, such as `waiting, review 17 finished:
/// 1 blocker` or `preparing, waiting for disk space`.
fn workspace_status_cell(
    workspace: &Workspace,
    status: ListStatus,
    entries: &[&QueueEntry],
) -> Cell {
    let (mut label, style) = statuses::place_cell(status, entries);
    // The agent's entry names the blockers the preparation waits for.
    let waits = (workspace.preparation_waits.as_ref())
        .filter(|waits| !matches!(waits, PreparationWait::Blockers { .. }));
    if let Some(waits) = waits {
        label += &format!(", waiting for {waits}");
    }
    if let Some(restart) = &workspace.restart {
        label += &format!(", {}", restart_label(restart));
    }
    match &workspace.latest_review {
        Some(review) => (format!("{label}, {}", review_label(review)), style),
        None => (label, style),
    }
}

/// A workspace's latest review as a row names it, such as `review 5
/// reviewing by 53 Review of fix-login`.
pub fn review_label(review: &crate::reviews::ReviewStatus) -> String {
    let by = (review.reviewer.as_ref())
        .map_or_else(String::new, |reviewer| format!(" by {}", reviewer.label()));
    format!("review {} {}{by}", review.id, review.status)
}

fn usage_cell(workspace: &Workspace) -> Cell {
    (
        workspace
            .usage
            .as_ref()
            .map(usage_label)
            .unwrap_or_default(),
        Some(Style::Muted),
    )
}

/// A duration in minutes and seconds, such as `3m 12s`.
pub fn duration_label(took: std::time::Duration) -> String {
    match took.as_secs() {
        seconds @ ..60 => format!("{seconds}s"),
        seconds => format!("{}m {}s", seconds / 60, seconds % 60),
    }
}

/// How lists and status show what a workspace's processes use:
/// `12% CPU, 640 MiB`, without CPU until the daemon has measured it.
pub fn usage_label(usage: &WorkspaceUsage) -> String {
    let memory = size_label(usage.memory_bytes);
    match usage.cpu_percent {
        Some(cpu) => format!("{cpu:.0}% CPU, {memory}"),
        None => memory,
    }
}

/// One aligned row per workspace: a status marker, the number, the name,
/// the repository when the rows span several (`(id, name)` pairs), the
/// mode, the status, what its processes use, its progress, and its agent's
/// status line, else the linked issue's title when known.
pub fn workspace_rows(
    workspaces: &[Workspace],
    repositories: &[(String, String)],
    statuses: &Statuses,
    palette: Palette,
    width: Option<usize>,
) -> Vec<String> {
    let cells = workspaces
        .iter()
        .map(|w| {
            let status = statuses.of(w);
            (
                status,
                workspace_status_cell(w, status, &statuses.entries(w)),
            )
        })
        .collect();
    rows_with_status(workspaces, repositories, cells, palette, width, true)
}

fn indented(name: &str, depth: usize) -> String {
    match depth {
        0 => name.to_owned(),
        depth => format!("{}└ {name}", "  ".repeat(depth - 1)),
    }
}

/// What a workspace row ends with: its agent's status line, else what it
/// names as its work.
fn workspace_text(workspace: &Workspace) -> String {
    match status_line(workspace.progress.as_ref()) {
        Some(status) => status.to_owned(),
        None => workspace_subject(workspace),
    }
}

fn status_line(progress: Option<&Progress>) -> Option<&str> {
    progress?.status.as_deref()
}

/// The most columns a progress cell shows of the step under way.
const STEP_WIDTH: usize = 32;

/// How far along a space's agent is, as `3/5 Fix the timeout`: the done
/// steps out of all, and the step under way.
fn progress_cell(progress: Option<&Progress>) -> Cell {
    let Some(progress) = progress.filter(|progress| !progress.steps.is_empty()) else {
        return (String::new(), None);
    };
    let count = format!("{}/{}", progress.done(), progress.steps.len());
    let text = match progress.current_step() {
        Some(step) => format!(
            "{count} {}",
            shoal_text::cut_width(step.name.clone(), STEP_WIDTH)
        ),
        None => count,
    };
    (text, None)
}

/// What a workspace row names as its work: the CI job it runs, or the
/// first linked issue's title when known.
fn workspace_subject(workspace: &Workspace) -> String {
    match &workspace.job {
        Some(job) => job_subject(job),
        None => workspace.links.issue_title().unwrap_or_default().to_owned(),
    }
}

pub fn chat_entries(chats: &[Space], palette: Palette, width: Option<usize>) -> Entries {
    let (markers, cells): (Vec<_>, Vec<_>) = (chats.iter())
        .map(|chat| chat_row(chat, (ListStatus::of(chat), &[]), 0, palette))
        .unzip();
    let labels = markers
        .into_iter()
        .zip(aligned_to(cells, palette, title_limit(width)))
        .map(|(marker, row)| format!("{marker} {row}"));
    chats
        .iter()
        .map(|chat| chat.id.to_string())
        .zip(labels)
        .collect()
}

/// A chat's row: its status marker, number and name, its mode, its status,
/// its progress, and its agent's status line, else its agent.
fn chat_row(
    chat: &Space,
    (status, entries): (ListStatus, &[&QueueEntry]),
    depth: usize,
    palette: Palette,
) -> (String, [Cell; 8]) {
    (
        status.marker(palette),
        [
            (chat.selecting_number()).map_or((String::new(), None), number_cell),
            (indented(&chat.name, depth), Some(Style::Heading)),
            (String::new(), None),
            chat_mode_cell(chat),
            chat_status_cell(chat, status, entries),
            (String::new(), None),
            progress_cell(chat.progress.as_ref()),
            (
                status_line(chat.progress.as_ref())
                    .or(chat.agent.as_ref().map(|agent| agent.name()))
                    .unwrap_or_default()
                    .to_owned(),
                None,
            ),
        ],
    )
}

/// `workspace_rows` with a status, which picks the marker, and a status cell
/// per workspace.
/// `with_markers` starts each row with its state marker, which multi-select
/// pickers leave out beside their selection marks.
pub(super) fn rows_with_status(
    workspaces: &[Workspace],
    repositories: &[(String, String)],
    statuses: Vec<(ListStatus, Cell)>,
    palette: Palette,
    width: Option<usize>,
    with_markers: bool,
) -> Vec<String> {
    let (markers, statuses): (Vec<_>, Vec<_>) = statuses
        .into_iter()
        .map(|(status, cell)| (status.marker(palette), cell))
        .unzip();
    let cells: Vec<[Cell; 8]> = workspaces
        .iter()
        .zip(repository_column(workspaces, repositories))
        .zip(statuses)
        .map(|((w, repository), status)| {
            [
                number_cell(w.number),
                (w.name.to_string(), Some(Style::Heading)),
                (repository, None),
                workspace_mode_cell(w),
                status,
                usage_cell(w),
                progress_cell(w.progress.as_ref()),
                (workspace_text(w), None),
            ]
        })
        .collect();
    markers
        .into_iter()
        .zip(aligned_to(cells, palette, title_limit(width)))
        .map(|(marker, row)| {
            if with_markers {
                format!("{marker} {row}")
            } else {
                row
            }
        })
        .collect()
}

/// A space's `mode`, which rows leave out when it is the kind's `usual`
/// mode or none.
pub fn mode_cell(mode: Option<&ModeName>, usual: &ModeName) -> Cell {
    let shown = mode.filter(|mode| *mode != usual);
    (shown.map(ToString::to_string).unwrap_or_default(), None)
}

/// A workspace's mode, left out for `worker`.
pub fn workspace_mode_cell(workspace: &Workspace) -> Cell {
    mode_cell(workspace.mode.as_ref(), &ModeName::DEFAULT)
}

/// The mode of a space with a worktree or without, as `worktree` says, left
/// out when it is the usual one there.
pub fn space_mode_cell(worktree: bool, mode: Option<&ModeName>) -> Cell {
    let usual = match worktree {
        true => ModeName::DEFAULT,
        false => crate::model::chat_mode(),
    };
    mode_cell(mode, &usual)
}

/// A chat's mode, left out for `chat`.
pub fn chat_mode_cell(chat: &Space) -> Cell {
    mode_cell(chat.mode.as_ref(), &crate::model::chat_mode())
}

fn number_cell(number: SpaceNumber) -> Cell {
    (
        shoal_selectors::Selector::from(number).to_string(),
        Some(Style::Muted),
    )
}

/// Rows of `width` with a state marker before their cells cut the title.
fn title_limit(width: Option<usize>) -> Option<WidthLimit> {
    width.map(|width| WidthLimit {
        column: 7,
        width: width.saturating_sub(2),
    })
}

fn queue_status_cell(entry: &QueueEntry) -> Cell {
    let status = ListStatus::of_entry(entry);
    let label = status.label().to_owned();
    let mut text = match entry.position {
        Some(position) => format!("{label}, position {position}"),
        None => label,
    };
    if let Some(rank) = (entry.rank.as_ref()).filter(|_| entry.state == QueueState::Queued) {
        text += &format!(", {}", rank_label(rank));
    }
    (text + &waiting_reasons(entry), Some(status.style()))
}

/// What a queue entry waits for besides its place, each after a comma:
/// `, blocked by api`, `, after an update` or `, held by low disk space`,
/// with a waiting build's estimate, or why a failed launch did not start.
fn waiting_reasons(entry: &QueueEntry) -> String {
    if let Some(error) = &entry.error {
        return format!(": {error}");
    }
    let mut text = String::new();
    text += &blocked_by(entry);
    if entry.waits_for_update && entry.state == QueueState::Queued {
        text += ", after an update";
    }
    if let Some(held) = (entry.held_by.as_ref()).filter(|_| entry.state == QueueState::Queued) {
        text += &format!(", held by {}", held_by_label(held));
    }
    if let Some(estimate) = (entry.estimate.as_ref()).filter(|_| entry.state == QueueState::Queued)
    {
        text += &format!(", estimate {}", estimate_label(estimate));
    }
    text
}

/// A waiting entry's rank: its priority and tier, each with the work it
/// took that from and why, as in `priority urgent (from 7, its parent),
/// finishing (from 12, blocked on this)`, then the areas it shares, as in
/// `, sharing area/daemon: 12, 15; area/cli: 3`. Work that its kind puts
/// first says that instead.
fn rank_label(rank: &QueueRank) -> String {
    if let Some(first) = rank.first {
        return first_label(first);
    }
    let tier = match rank.tier {
        Tier::Conflicting => "conflicting",
        Tier::New => "new",
        Tier::Started => "started",
        Tier::Finishing => "finishing",
        Tier::Checking => "checking",
    };
    format!(
        "priority {}{}, {tier}{}{}",
        rank.priority,
        inherited_label(rank.priority_from.as_ref()),
        inherited_label(rank.tier_from.as_ref()),
        shared_areas_label(&rank.shared_areas)
    )
}

/// Why work of a kind that goes first ranks there, as in `ahead of every
/// priority, as a seed build`.
fn first_label(first: First) -> String {
    let kind = match first {
        First::SeedBuild => "a seed build",
    };
    format!("ahead of every priority, as {kind}")
}

/// The areas a launch shares, each with the spaces holding it, as in
/// `, sharing area/daemon: 12, 15; area/cli: 3`; nothing when it shares
/// none.
fn shared_areas_label(shared: &[SharedArea]) -> String {
    if shared.is_empty() {
        return String::new();
    }
    let areas: Vec<String> = (shared.iter())
        .map(|shared| format!("{}: {}", shared.area, shared.spaces.join(", ")))
        .collect();
    format!(", sharing {}", areas.join("; "))
}

/// The work a rank was taken from and why, as in ` (from 12, blocked on
/// this)`; nothing for a rank of the entry's own.
fn inherited_label(inherited: Option<&InheritedRank>) -> String {
    let Some(inherited) = inherited else {
        return String::new();
    };
    let why = match inherited.dependency {
        Dependency::Blocked => "blocked on this",
        Dependency::Parent => "its parent",
        Dependency::Thread => "a space whose thread it holds",
        Dependency::Stacked => "stacked on this",
        Dependency::Lease => "waiting for its lease",
        Dependency::Serves => "which it serves",
    };
    format!(" (from {}, {why})", inherited.from)
}

/// Why an agent is asleep and what wakes it, `critical memory pressure;
/// wakes once an update arrives for it`, or once that came, what holds back
/// its restore: `idle while the user is away; due to wake, held by
/// machine.max_heavy_agents`.
pub fn asleep_label(asleep: &Asleep) -> String {
    match &asleep.held_by {
        Some(held) => format!(
            "{}; due to wake, held by {}",
            asleep.reason(),
            held_by_label(held)
        ),
        None => format!("{}; wakes once {}", asleep.reason(), asleep.wakes_when()),
    }
}

/// When the agent of a space restarts for the restart the daemon recorded:
/// once its turn ends, in turn with the other sequential restarts, or once
/// the restart under way started it.
pub fn restart_label(restart: &AgentRestart) -> &'static str {
    match (restart.wait, restart.sequential) {
        (true, _) => "restarts once its turn ends",
        (false, true) => "restarts in turn",
        (false, false) => "restarts once it runs again",
    }
}

/// The commands that wake the asleep agent of the space numbered `number`
/// now.
pub fn wake_now(number: SpaceNumber) -> String {
    format!(
        "wake it now with shoal attach {number} or shoal queue start {number}",
        number = shoal_selectors::Selector::from(number)
    )
}

/// What a queue entry starts: a launch's issue title, a restore, or a CI job.
fn queue_subject(entry: &QueueEntry) -> String {
    match (entry.kind, &entry.job) {
        (QueueKind::Launch, _) => entry.issue_title.clone().unwrap_or_default(),
        (QueueKind::Restore, _) => format!("Restore of {}", entry.agent),
        (QueueKind::Job, Some(job)) => job_subject(job),
        (QueueKind::Job, None) => "CI job".into(),
        (QueueKind::Command, _) => {
            format!("shoal run {}", entry.command.as_deref().unwrap_or_default())
        }
        (QueueKind::SeedBuild, _) => "Seed build".into(),
    }
}

/// `CI job ci.yml / rust for PR #12`, naming the workflow where the forge
/// reports it and the PR or branch the run is for.
pub fn job_subject(queued: &crate::model::QueuedJob) -> String {
    use crate::forge::ci::runner::Trigger;
    let mut subject = match &queued.run.workflow {
        Some(workflow) => format!("CI job {workflow} / {}", queued.job.name),
        None => format!("CI job {}", queued.job.name),
    };
    match &queued.run.trigger {
        Trigger::Pull { number } => {
            let pull = shoal_protocol::entities::item_text(
                crate::forge::items::link::LinkKind::Pr,
                &crate::forge::items::reference::ItemInput::Number(number.get()),
            );
            subject += &format!(" for {pull}");
        }
        Trigger::Branch(branch) => subject += &format!(" on {branch}"),
        Trigger::Other => {}
    }
    subject
}

/// One aligned row per agent queue entry: the number of its space, which
/// `shoal queue start` and `cancel` take, its space's name, its repository
/// when the entries span several, its machine when any waits on another,
/// its mode, its place in its machine's queue, and what it starts.
/// A row for each of `entries`, then for each start waiting in the hub's
/// pool, in one table.
pub fn queue_rows(
    entries: &[MachineEntry],
    pooled: &[PooledEntry],
    repositories: &[Repository],
    numbers: &SpaceNumbers,
    palette: Palette,
) -> Vec<String> {
    let names = (entries.iter()).map(|listed| queue_repository(listed, repositories));
    let pooled_names = (pooled.iter()).map(|space| Some(pooled_repository(space)));
    let mut names = named_repository_cells(names.chain(pooled_names)).into_iter();
    let mut machines = queue_machine_cells(entries, !pooled.is_empty()).into_iter();
    let mut cells: Vec<[Cell; 7]> = (entries.iter())
        .map(|listed| {
            let entry = &listed.entry;
            let number = entry.space().and_then(|space| numbers.get(space));
            [
                number.map_or((String::new(), None), |number| number_cell(*number)),
                (entry.name.to_string(), Some(Style::Heading)),
                (names.next().unwrap_or_default(), None),
                (machines.next().unwrap_or_default(), None),
                mode_cell(entry.mode.as_ref(), &ModeName::DEFAULT),
                queue_status_cell(entry),
                (queue_subject(entry), None),
            ]
        })
        .collect();
    cells
        .extend((pooled.iter()).map(|space| pooled_cells(space, names.next().unwrap_or_default())));
    let statuses = (entries.iter())
        .map(|listed| ListStatus::of_entry(&listed.entry))
        .chain(pooled.iter().map(|_| ListStatus::Queued));
    statuses
        .zip(aligned(cells, palette))
        .map(|(status, row)| format!("{} {row}", status.marker(palette)))
        .collect()
}

/// The cells of a start or CI job that waits in the hub's pool, in
/// `repository`, whose machine column names the pool and whose last column
/// a CI job's kind.
fn pooled_cells(space: &PooledEntry, repository: String) -> [Cell; 7] {
    let task = space.task.map(|task| task.label().to_owned());
    [
        number_cell(space.number),
        (space.name.to_string(), Some(Style::Heading)),
        (repository, None),
        ("pool".into(), None),
        (String::new(), None),
        (
            "queued, waits for a machine with room".into(),
            Some(ListStatus::Queued.style()),
        ),
        (task.unwrap_or_default(), None),
    ]
}

/// The name of the repository a pooled start starts in, as the hub has it.
fn pooled_repository(space: &PooledEntry) -> &str {
    (space.repository.as_ref()).map_or("unknown repository", |repository| repository.name.as_str())
}

/// The name of the repository `listed` starts in: one of this machine's
/// `repositories`, or as its own machine tells it.
fn queue_repository<'a>(
    listed: &'a MachineEntry,
    repositories: &'a [Repository],
) -> Option<&'a str> {
    match &listed.repository {
        Some(repository) => Some(repository.name.as_str()),
        None => (repositories.iter())
            .find(|repo| listed.entry.repository_id.as_ref() == Some(&repo.id))
            .map(Repository::display_name),
    }
}

/// Each entry's machine, or empty cells while every entry waits on this
/// machine and no start waits in the pool, which `pooled` says.
fn queue_machine_cells(entries: &[MachineEntry], pooled: bool) -> Vec<String> {
    let elsewhere = pooled || entries.iter().any(|listed| listed.elsewhere().is_some());
    (entries.iter())
        .map(|listed| match (elsewhere, &listed.machine) {
            (true, Some(machine)) => machine.name.clone(),
            _ => String::new(),
        })
        .collect()
}

/// A line for each machine whose queue the listing lacks, with why.
pub fn unreachable_queue_lines(queues: &Queues) -> Vec<String> {
    let machines = (queues.unreachable.iter())
        .map(|queue| format!("{}: unreachable: {}", queue.machine.name, queue.error));
    let hub = (queues.hub_unreachable.iter())
        .map(|error| format!("Other machines: the hub cannot be asked: {error}"));
    machines.chain(hub).collect()
}

/// `pr12` or `i3` for a linked item, `workspace` for a mark made
/// while nothing was linked.
pub fn mark_label(mark: &ReviewMark) -> String {
    let (Some(kind), Some(url)) = (mark.kind, &mark.url) else {
        return "workspace".into();
    };
    shoal_protocol::entities::item_text(
        kind.into(),
        &crate::forge::items::reference::ItemInput::Number(url.number().get()),
    )
}

/// Each workspace's repository name, or empty cells when all share one.
/// Repositories are `(id, name)` pairs.
fn repository_column(workspaces: &[Workspace], repositories: &[(String, String)]) -> Vec<String> {
    repository_cells(
        workspaces.iter().map(|w| Some(w.repository_id())),
        repositories,
    )
}

pub fn repository_cells<'a>(
    ids: impl Iterator<Item = Option<&'a RepositoryId>>,
    repositories: &'a [(String, String)],
) -> Vec<String> {
    named_repository_cells(ids.map(|repository| {
        let named =
            repository.and_then(|repository| repositories.iter().find(|(id, _)| repository == id));
        named.map(|(_, name)| name.as_str())
    }))
}

pub fn named_repository_cells<'a>(names: impl Iterator<Item = Option<&'a str>>) -> Vec<String> {
    let names: Vec<&str> = names
        .map(|name| name.unwrap_or("unknown repository"))
        .collect();
    let several = names.iter().collect::<HashSet<_>>().len() > 1;
    names
        .into_iter()
        .map(|name| if several { name.into() } else { String::new() })
        .collect()
}

pub type Cell = (String, Option<Style>);

/// The number of each space a listing names, on any machine, by its ID.
pub type SpaceNumbers = HashMap<SpaceId, SpaceNumber>;

/// Rows padded into columns two spaces apart. Columns empty in every row are
/// dropped, and each row ends at its last non-empty cell.
pub fn aligned<const N: usize>(rows: Vec<[Cell; N]>, palette: Palette) -> Vec<String> {
    aligned_to(rows, palette, None)
}

/// The rows' width limit, met by cutting the cells of one column, usually
/// free text, so the columns after it stay aligned and visible.
#[derive(Clone, Copy)]
pub struct WidthLimit {
    pub column: usize,
    pub width: usize,
}

/// A fitted column keeps this many columns however narrow the limit.
const MIN_FITTED: usize = 12;

/// `aligned`, cutting `limit`'s column with an ellipsis where rows would
/// exceed its width.
pub fn aligned_to<const N: usize>(
    rows: Vec<[Cell; N]>,
    palette: Palette,
    limit: Option<WidthLimit>,
) -> Vec<String> {
    let mut widths: Vec<usize> = (0..N)
        .map(|column| {
            rows.iter()
                .map(|row| shoal_text::width(&row[column].0))
                .max()
                .unwrap_or(0)
        })
        .collect();
    if let Some(limit) = limit {
        narrow(&mut widths, limit);
    }
    let rows = rows.into_iter().map(|row| {
        let mut column = 0;
        row.map(|(text, style)| {
            let cell = (shoal_text::cut_width(text, widths[column]), style);
            column += 1;
            cell
        })
    });
    rows.map(|row| {
        let last = row.iter().rposition(|(text, _)| !text.is_empty());
        let mut line = String::new();
        let mut first = true;
        for (column, (text, style)) in row.into_iter().enumerate() {
            if widths[column] == 0 || Some(column) > last {
                continue;
            }
            if !std::mem::take(&mut first) {
                line.push_str("  ");
            }
            let padding = if Some(column) == last {
                0
            } else {
                widths[column] - shoal_text::width(&text)
            };
            line.push_str(&match style {
                Some(style) if !text.is_empty() => palette.paint(style, text),
                _ => text,
            });
            line.push_str(&" ".repeat(padding));
        }
        line
    })
    .collect()
}

fn narrow(widths: &mut [usize], limit: WidthLimit) {
    let shown = widths.iter().filter(|width| **width > 0).count();
    let total = widths.iter().sum::<usize>() + 2 * shown.saturating_sub(1);
    let Some(excess) = total.checked_sub(limit.width) else {
        return;
    };
    let column = &mut widths[limit.column];
    *column = column.saturating_sub(excess).max(MIN_FITTED.min(*column));
}

pub fn repository_label(repo: &Repository, palette: Palette) -> String {
    format!(
        "{}  {}",
        palette.paint(Style::Heading, repo.display_name()),
        palette.paint(Style::Muted, &repo.source)
    )
}

/// How long a picker waits on a checkout's origin, as on a volume that stopped
/// answering, before labelling the repository by its recorded source.
const REMOTE_READ_LIMIT: Duration = Duration::from_secs(3);

/// Picker entries that stay unambiguous when repositories share a name.
pub async fn repository_choices(repos: Vec<Repository>) -> Entries {
    repository_entries(repos, crate::cli::checkouts::origin_url).await
}

async fn repository_entries(
    repos: Vec<Repository>,
    read: impl AsyncFn(&Path) -> Result<Option<String>>,
) -> Entries {
    let shared = shared_names(&repos);
    let sources = distinguishing_sources(&repos, &shared, read).await;
    let labels = distinct_labels(&repos, &sources, &shared);
    repos
        .into_iter()
        .map(|repo| repo.id.into())
        .zip(labels)
        .collect()
}

/// Each repository's [`name_label`], followed by its source when that still
/// leaves two alike, as for checkouts from the same host.
fn distinct_labels(
    repos: &[Repository],
    sources: &[String],
    shared: &HashSet<&str>,
) -> Vec<String> {
    let labels: Vec<_> = repos
        .iter()
        .zip(sources)
        .map(|(repo, source)| name_label(repo, source, shared))
        .collect();
    labels
        .iter()
        .zip(sources)
        .map(|(label, source)| {
            if labels.iter().filter(|other| *other == label).count() > 1 {
                format!("{label}  {source}")
            } else {
                label.clone()
            }
        })
        .collect()
}

/// The repository's name, with the host of `source`, or `local`, when its
/// name is `shared`.
fn name_label(repo: &Repository, source: &str, shared: &HashSet<&str>) -> String {
    let name = repo.display_name();
    if !shared.contains(name) {
        return name.to_owned();
    }
    match crate::repository::host(source) {
        Some(host) => format!("{name} ({host})"),
        None => format!("{name} (local)"),
    }
}

fn shared_names(repos: &[Repository]) -> HashSet<&str> {
    let mut seen = HashSet::new();
    repos
        .iter()
        .map(crate::model::Repository::display_name)
        .filter(|name| !seen.insert(*name))
        .collect()
}

/// Each repository's source, with a checkout whose name is `shared` given
/// its origin's URL to tell it apart by host. Only those checkouts start
/// Git, all at once, and one whose origin `read` cannot give within
/// [`REMOTE_READ_LIMIT`] keeps its recorded source.
async fn distinguishing_sources(
    repos: &[Repository],
    shared: &HashSet<&str>,
    read: impl AsyncFn(&Path) -> Result<Option<String>>,
) -> Vec<String> {
    let read = &read;
    join_all(repos.iter().map(|repo| async move {
        let checkout =
            shared.contains(repo.display_name()) && crate::repository::host(&repo.source).is_none();
        if !checkout {
            return repo.source.clone();
        }
        match tokio::time::timeout(REMOTE_READ_LIMIT, read(Path::new(&repo.source))).await {
            Ok(Ok(Some(url))) => url,
            _ => repo.source.clone(),
        }
    }))
    .await
}

/// Preserve the argument and resolve existing paths in the caller's directory.
pub fn repository_selector(value: String) -> Result<crate::repository::Selector> {
    crate::repository::named(value)
}

#[cfg(test)]
mod tests;
