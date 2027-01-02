use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use std::{
    collections::{HashMap, HashSet},
    path::Path,
    time::Duration,
};

use super::Entries;

mod found;
mod machines;
mod pool_bids;
mod pooled;
mod queue_groups;
mod remote;
mod running_builds;
mod statuses;
mod tree;

pub use found::found_lines;
pub(in crate::cli::ui) use found::judged_found_lines;
pub use machines::Machines;
pub use pool_bids::pool_bid_lines;
use pooled::{pooled_cells, pooled_repository};
pub use queue_groups::{group_queue, queue_lines};
pub use remote::{judged_remote_rows, remote_rows};
pub use running_builds::running_build_lines;
pub use statuses::Statuses;
pub use tree::{Elsewhere, Listing, space_tree_rows};

use anyhow::Result;
use futures_util::future::join_all;

use crate::client::output::queue::blocked_by;
pub use crate::client::output::queue::{estimate_label, wait_label};
use crate::{
    cli::{
        list_status::{ListStatus, ListStatusStyle},
        output::{Palette, Style},
    },
    config::modes::ModeName,
    model::{
        AgentRestart, Asleep, MachineEntry, PreparationWait, QueueEntry, Queues, Repository,
        ReviewMark, Space, WorkspaceUsage,
    },
    state::{AgentState, QueueKind, QueueState},
};
use shoal_protocol::queue::holds::held_by_label;
pub use shoal_protocol::queue::holds::size_label;
use shoal_protocol::{
    model::PooledEntry,
    progress::Progress,
    rank::{Dependency, InheritedRank, Last, QueueRank, SharedArea, Tier},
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

/// The space's status, with the places of `entries`, the agents and tasks
/// queued in it, and what its worktree's preparation waits for besides their
/// blockers, followed by when its agent restarts and its worktree's latest
/// review, such as `waiting, review 17 finished: 1 blocker` or `preparing,
/// waiting for disk space`.
fn space_status_cell(space: &Space, status: ListStatus, entries: &[&QueueEntry]) -> Cell {
    let (mut label, style) = statuses::place_cell(status, entries);
    let worktree = space.worktree();
    // The agent's entry names the blockers the preparation waits for.
    let waits = (worktree.and_then(|worktree| worktree.preparation_waits.as_ref()))
        .filter(|waits| !matches!(waits, PreparationWait::Blockers { .. }));
    if let Some(waits) = waits {
        label += &format!(", waiting for {waits}");
    }
    if let Some(restart) = &space.restart {
        label += &format!(", {}", restart_label(restart));
    }
    if let Some(review) = worktree.and_then(|worktree| worktree.latest_review.as_ref()) {
        label += &format!(", {}", review_label(review));
    }
    (label, style)
}

pub fn review_label(review: &crate::reviews::ReviewStatus) -> String {
    let by = (review.reviewer.as_ref())
        .map_or_else(String::new, |reviewer| format!(" by {}", reviewer.label()));
    format!("review{} {}{by}", review.number, review.status)
}

fn usage_cell(space: &Space) -> Cell {
    (
        space.usage.as_ref().map(usage_label).unwrap_or_default(),
        Some(Style::Muted),
    )
}

pub fn duration_label(took: std::time::Duration) -> String {
    match took.as_secs() {
        seconds @ ..60 => format!("{seconds}s"),
        seconds => format!("{}m {}s", seconds / 60, seconds % 60),
    }
}

pub fn usage_label(usage: &WorkspaceUsage) -> String {
    let memory = size_label(usage.memory_bytes);
    match usage.cpu_percent {
        Some(cpu) => format!("{cpu:.0}% CPU, {memory}"),
        None => memory,
    }
}

pub fn space_rows(
    spaces: &[Space],
    repositories: &[(String, String)],
    statuses: &Statuses,
    palette: Palette,
    width: Option<usize>,
) -> Vec<String> {
    let cells = (spaces.iter())
        .map(|space| {
            let status = statuses.of(space);
            let cell = space_status_cell(space, status, &statuses.entries(space));
            (status, cell)
        })
        .collect();
    rows_with_status(spaces, repositories, cells, palette, width, true)
}

fn indented(name: &str, depth: usize) -> String {
    match depth {
        0 => name.to_owned(),
        depth => format!("{}└ {name}", "  ".repeat(depth - 1)),
    }
}

/// Its status line, else the CI job it runs, else its issue, else its agent
/// unless the row's `status` names it already.
fn space_text(space: &Space, status: &str) -> String {
    if let Some(line) = status_line(space.progress.as_ref()) {
        return line.to_owned();
    }
    if let Some(job) = &space.job {
        return job_subject(job);
    }
    let agent = || {
        let name = space.agent.as_ref().map(|agent| agent.name());
        name.filter(|name| !status.contains(name))
    };
    (space.links.issue_title().or_else(agent))
        .unwrap_or_default()
        .to_owned()
}

fn status_line(progress: Option<&Progress>) -> Option<&str> {
    progress?.status.as_deref()
}

const STEP_WIDTH: usize = 32;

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

/// The cells of a space's row, with the `status` and `repository` its caller
/// words.
fn space_cells(space: &Space, repository: Cell, status: Cell, depth: usize) -> [Cell; 8] {
    let text = space_text(space, &status.0);
    [
        (space.selecting_number()).map_or((String::new(), None), number_cell),
        (indented(&space.name, depth), Some(Style::Heading)),
        repository,
        space_mode_cell(space.worktree().is_some(), space.mode.as_ref()),
        status,
        usage_cell(space),
        progress_cell(space.progress.as_ref()),
        (text, None),
    ]
}

/// `with_markers` starts each row with its state marker, which multi-select
/// pickers leave out beside their selection marks.
pub(super) fn rows_with_status(
    spaces: &[Space],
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
    let cells = (spaces.iter())
        .zip(repository_column(spaces, repositories))
        .zip(statuses)
        .map(|((space, repository), status)| space_cells(space, (repository, None), status, 0))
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

/// A space's `mode`, which rows leave out when it is the `usual` one or none.
pub fn mode_cell(mode: Option<&ModeName>, usual: &ModeName) -> Cell {
    let shown = mode.filter(|mode| *mode != usual);
    (shown.map(ToString::to_string).unwrap_or_default(), None)
}

/// A space usually runs the mode a start without one gives it: the default
/// with a worktree, `chat` without.
pub fn space_mode_cell(worktree: bool, mode: Option<&ModeName>) -> Cell {
    let usual = match worktree {
        true => ModeName::DEFAULT,
        false => crate::model::chat_mode(),
    };
    mode_cell(mode, &usual)
}

fn number_cell(number: SpaceNumber) -> Cell {
    (
        shoal_selectors::Selector::from(number).to_string(),
        Some(Style::Muted),
    )
}

fn title_limit(width: Option<usize>) -> Option<WidthLimit> {
    width.map(|width| WidthLimit {
        column: 7,
        width: width.saturating_sub(2),
    })
}

/// The state of the waiting `entry`, with its place, rank and what it
/// waits for, as `queued, position 2, priority normal, new, held by
/// machine.max_heavy_agents`.
pub fn queue_status_label(entry: &QueueEntry) -> String {
    queue_status_cell(entry, false).0
}

/// `hold_shown` leaves out a hold of the entry's whole machine that the
/// listing names above it.
fn queue_status_cell(entry: &QueueEntry, hold_shown: bool) -> Cell {
    let status = ListStatus::of_entry(entry);
    let label = status.label().to_owned();
    let mut text = match entry.position {
        Some(position) => format!("{label}, position {position}"),
        None => label,
    };
    if let Some(rank) = (entry.rank.as_ref()).filter(|_| entry.state == QueueState::Queued) {
        text += &format!(", {}", rank_label(rank));
    }
    (
        text + &waiting_reasons(entry, hold_shown),
        Some(status.style()),
    )
}

/// Why the `entry` waits; `hold_shown` leaves out a hold of its whole
/// machine that the listing names above it.
fn waiting_reasons(entry: &QueueEntry, hold_shown: bool) -> String {
    if let Some(error) = &entry.error {
        return format!(": {error}");
    }
    let mut text = String::new();
    text += &blocked_by(entry);
    let wait = (entry.wait.as_ref()).filter(|_| entry.state == QueueState::Queued);
    if let Some(label) = wait.and_then(|wait| wait_label(wait, hold_shown)) {
        text += &format!(", {label}");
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
/// `, sharing area/daemon: 12, 15; area/cli: 3`. Work that ranks last
/// says that instead.
fn rank_label(rank: &QueueRank) -> String {
    if let Some(last) = rank.last {
        return last_label(last);
    }
    let tier = match rank.tier {
        Tier::Conflicting => "conflicting",
        Tier::New => "new",
        Tier::Started => "started",
        Tier::Finishing => "finishing",
        Tier::Checking => "checking",
        Tier::Merging => "merging",
    };
    format!(
        "priority {}{}, {tier}{}{}",
        rank.priority,
        inherited_label(rank.priority_from.as_ref()),
        inherited_label(rank.tier_from.as_ref()),
        shared_areas_label(&rank.shared_areas)
    )
}

fn last_label(last: Last) -> String {
    let kind = match last {
        Last::SeedBuild => "a seed build",
    };
    format!("after every priority, as {kind} no waiting work needs")
}

fn shared_areas_label(shared: &[SharedArea]) -> String {
    if shared.is_empty() {
        return String::new();
    }
    let areas: Vec<String> = (shared.iter())
        .map(|shared| format!("{}: {}", shared.area, shared.spaces.join(", ")))
        .collect();
    format!(", sharing {}", areas.join("; "))
}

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
        Dependency::Lock => "blocked on a lock it holds",
        Dependency::Cache => "waiting for a cache it holds",
        Dependency::Probe => "probing whether it waits on this",
    };
    format!(" (from {}, {why})", inherited.from)
}

pub fn asleep_label(asleep: &Asleep, sleep: Option<crate::state::Sleep>) -> String {
    use shoal_protocol::agent_ends::Wake;

    let reason = asleep.reason();
    if sleep == Some(crate::state::Sleep::Manual) {
        return format!("{reason}. Manual sleep holds updates");
    }
    let Some(held) = &asleep.held else {
        return format!("{reason}; wakes once {}", asleep.wakes_when());
    };
    let hold = held_by_label(held);
    match asleep.cause.wakes(asleep.between_turns, asleep.readings) {
        Wake::Update => format!("{reason}. An update arrived; held back: {hold}"),
        _ => format!("{reason}; due to wake, held by {hold}"),
    }
}

/// When the agent of a space restarts for the restart the daemon recorded:
/// once its turn ends, in turn with the other sequential restarts, or once
/// the restart under way started it.
pub fn restart_label(restart: &AgentRestart) -> &'static str {
    match (restart.now, restart.sequential) {
        (false, false) => "restarts once its turn ends",
        (false, true) => "restarts in turn once it is idle",
        (true, true) => "restarts in turn",
        (true, false) => "restarts once it runs again",
    }
}

pub fn wake_now(number: SpaceNumber, sleep: Option<crate::state::Sleep>) -> String {
    if sleep == Some(crate::state::Sleep::Manual) {
        return format!(
            "end manual sleep with shoal sleep {} --undo",
            shoal_selectors::Selector::from(number)
        );
    }
    format!(
        "wake it now with shoal attach {number} or shoal queue start {number}",
        number = shoal_selectors::Selector::from(number)
    )
}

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

/// A row for each of `entries`, then for each start waiting in the hub's
/// pool, in one table. `holds_shown` leaves out each hold of a whole
/// machine, which the listing names above the rows.
pub fn queue_rows(
    entries: &[MachineEntry],
    pooled: &[PooledEntry],
    repositories: &[Repository],
    numbers: &SpaceNumbers,
    palette: Palette,
    holds_shown: bool,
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
                queue_status_cell(entry, holds_shown),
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

pub fn unreachable_queue_lines(queues: &Queues) -> Vec<String> {
    let machines = (queues.unreachable.iter())
        .map(|queue| format!("{}: unreachable: {}", queue.machine.name, queue.error));
    let hub = (queues.hub_unreachable.iter())
        .map(|error| format!("Other machines: the hub cannot be asked: {error}"));
    machines.chain(hub).collect()
}

pub fn mark_label(mark: &ReviewMark) -> String {
    let (Some(kind), Some(url)) = (mark.kind, &mark.url) else {
        return "workspace".into();
    };
    shoal_protocol::entities::item_text(
        kind.into(),
        &crate::forge::items::reference::ItemInput::Number(url.number().get()),
    )
}

/// Each space's repository name, or empty cells when all share one.
/// Repositories are `(id, name)` pairs.
fn repository_column(spaces: &[Space], repositories: &[(String, String)]) -> Vec<String> {
    let named = |space: &'_ Space| {
        let id = space.repository_id()?;
        let (_, name) = repositories
            .iter()
            .find(|(repository, _)| id == repository)?;
        Some(name.clone())
    };
    let names: Vec<Option<String>> = spaces.iter().map(named).collect();
    let several = names.iter().flatten().collect::<HashSet<_>>().len() > 1;
    (names.into_iter())
        .map(|name| name.filter(|_| several).unwrap_or_default())
        .collect()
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
