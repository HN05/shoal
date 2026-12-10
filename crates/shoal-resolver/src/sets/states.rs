//! The filters each kind's members match, from what their records report.
use shoal_forge_types::ci::JobState;
use shoal_forge_types::ci::check_state::CheckState;
use shoal_forge_types::ci::run_action::Run;
use shoal_forge_types::items::item::{Item, ItemState, PrSummary};
use shoal_protocol::list_status::ListStatus;
use shoal_protocol::space_state::{AgentStage, SpaceState};
use shoal_protocol::state::AgentState;
use shoal_protocol::threads::Thread;
use shoal_selectors::Filter;

/// A space's agent's turn, where it runs, then whether it is stopped,
/// queued, blocked, marked ready or done. A space whose machine reported no
/// state matches only what its status says.
pub(crate) fn of_space(state: Option<&SpaceState>, status: ListStatus) -> Vec<Filter> {
    let mut holds = Vec::new();
    if status == ListStatus::Ready {
        holds.push(Filter::Ready);
    }
    let Some(state) = state else {
        holds.extend(of_status(status));
        return holds;
    };
    holds.extend(match &state.agent {
        AgentStage::Running { turn: Some(turn) } => Some(of_turn(*turn)),
        AgentStage::Stopped { .. } | AgentStage::Asleep { .. } => Some(Filter::Stopped),
        AgentStage::Queued { .. } => Some(Filter::Queued),
        _ => None,
    });
    if state.work.blocked {
        holds.push(Filter::Blocked);
    }
    if state.work.done.is_some() {
        holds.push(Filter::Done);
    }
    holds
}

fn of_turn(turn: AgentState) -> Filter {
    match turn {
        AgentState::Working => Filter::Working,
        AgentState::Waiting => Filter::Waiting,
        AgentState::Idle => Filter::Idle,
    }
}

fn of_status(status: ListStatus) -> Option<Filter> {
    match status {
        ListStatus::Working => Some(Filter::Working),
        ListStatus::NeedsInput => Some(Filter::Waiting),
        ListStatus::Waiting => Some(Filter::Idle),
        ListStatus::Stopped | ListStatus::Asleep => Some(Filter::Stopped),
        ListStatus::Queued => Some(Filter::Queued),
        ListStatus::Blocked | ListStatus::PreparationBlocked => Some(Filter::Blocked),
        ListStatus::Finished => Some(Filter::Done),
        _ => None,
    }
}

/// An issue's or PR's state as the forge lists it. Its checks' state needs
/// its runs, which [`of_checks`] reads.
pub(crate) fn of_item(item: &Item) -> Vec<Filter> {
    let mut holds = vec![match item.state {
        ItemState::Open => Filter::Open,
        ItemState::Merged => Filter::Merged,
        ItemState::Closed => Filter::Closed,
    }];
    if item.pr.as_ref().is_some_and(|pr| pr.draft) {
        holds.push(Filter::Draft);
    }
    holds
}

/// Whether a PR's checks pass, fail or are pending, from its `runs`, newest
/// first: the newest run of each workflow counts.
pub(crate) fn of_checks(runs: &[Run]) -> Option<Filter> {
    let at_head = at_newest_commit(runs);
    let mut seen = std::collections::HashSet::new();
    let latest: Vec<Filter> = (at_head.into_iter())
        .filter(|run| seen.insert(run.workflow.clone()))
        .map(of_run)
        .collect();
    let any = |states: &[Filter]| latest.iter().any(|state| states.contains(state));
    match latest.is_empty() {
        true => None,
        false if any(&[Filter::Failed, Filter::Cancelled]) => Some(Filter::Failing),
        false if any(&[Filter::Queued, Filter::Running]) => Some(Filter::Pending),
        false => Some(Filter::Passing),
    }
}

/// The runs of `runs`, newest first, at the commit the newest of them ran
/// on, which is the PR's head as far as its runs tell: those at an earlier
/// head no longer count.
fn at_newest_commit(runs: &[Run]) -> Vec<&Run> {
    let head = runs.iter().find_map(run_commit);
    let at_head =
        |run: &&Run| head.is_none() || run_commit(run).is_none() || run_commit(run) == head;
    runs.iter().filter(at_head).collect()
}

/// The checks state of the PR numbered `pull`, from a repository's `runs`,
/// newest first. Where the listing names its head commit, only the runs on
/// that commit count, so a head no workflow has run on yet has none.
/// Otherwise those that ran for it count, or, where the forge names no PR
/// of a run, those on its head branch, unless they ran on a fork's.
pub(crate) fn of_pr_checks(runs: &[Run], pull: u64, pr: Option<&PrSummary>) -> Option<Filter> {
    let head_commit = pr
        .and_then(|pr| pr.head_commit.as_ref())
        .map(|commit| commit.as_str());
    let branch = pr.map(|pr| pr.head.as_str());
    let ran_for = |run: &&Run| match (head_commit, run_commit(run)) {
        (Some(head), Some(commit)) => commit == head,
        _ => match run.pull {
            Some(number) => number.get() == pull,
            None => !run.fork && branch.is_some() && run.branch.as_deref() == branch,
        },
    };
    let runs: Vec<Run> = runs.iter().filter(ran_for).cloned().collect();
    of_checks(&runs)
}

/// The commit a run reports its checks on.
fn run_commit(run: &Run) -> Option<&str> {
    let commit = run.pull_head.as_ref().or(run.commit.as_ref());
    commit.map(|commit| commit.as_str())
}

/// A run that waits for a maintainer's approval is queued, whatever the
/// forge reports of its jobs, and one its result says was cancelled is
/// cancelled.
pub(crate) fn of_run(run: &Run) -> Filter {
    match run.state {
        _ if run.waiting => Filter::Queued,
        // Forges that report a cancelled run as failed keep why in its result.
        _ if run.result == Some(CheckState::Cancelled) => Filter::Cancelled,
        JobState::Waiting => Filter::Queued,
        JobState::Running => Filter::Running,
        JobState::Finished => Filter::Passed,
        JobState::Failed => Filter::Failed,
        JobState::Cancelled => Filter::Cancelled,
    }
}

/// Open or resolved, and waiting while it awaits its holder.
pub(crate) fn of_thread(thread: &Thread) -> Vec<Filter> {
    match (thread.is_open(), thread.is_waiting()) {
        (false, _) => vec![Filter::Resolved],
        (true, true) => vec![Filter::Open, Filter::Waiting],
        (true, false) => vec![Filter::Open],
    }
}

pub(crate) fn of_alert(read: bool) -> Filter {
    match read {
        true => Filter::Read,
        false => Filter::Unread,
    }
}

pub(crate) fn of_machine(online: bool) -> Filter {
    match online {
        true => Filter::Online,
        false => Filter::Offline,
    }
}

#[cfg(test)]
mod tests;
