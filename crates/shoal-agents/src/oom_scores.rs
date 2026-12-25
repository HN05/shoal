//! A CI job's processes are those of its runner's scope, a seed build's those
//! of its step's process group. Every other entry's are those carrying its
//! execution's marker, and a command's also those below its child, short of
//! each wrapper and terminal server, which keep Shoal's floor.
use shoal_ids::execution_ids::ExecutionId;
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::Arc,
    time::Duration,
};

use anyhow::Result;
use shoal_schedule::stopping::{StopOrder, Work};

use crate::Agents;
use crate::daemon::Daemon;
use crate::log;
use crate::model::Execution;
use crate::process::identity;
use crate::process::oom;
use crate::queue::state::RunProcesses;

const INTERVAL: Duration = Duration::from_secs(10);

/// The places and workers the daemon starts inherit its score, so they keep the
/// floor: the score of the service manager that `inherited`, the daemon's
/// environment, names.
pub fn lower_own_score(inherited: &shoal_core::env::Environment) {
    match oom::lower_to_manager(inherited) {
        Ok(Some(floor)) => log!("OOM score lowered to {floor}, the service manager's"),
        Ok(None) => {}
        Err(error) => log!("OOM score not lowered: {error:#}"),
    }
}

pub async fn run(agents: Arc<Agents>, daemon: Arc<dyn Daemon>) {
    let mut failing = false;
    loop {
        match agents
            .slow_record
            .pass("OOM scores", agents.score_for_oom(&*daemon))
            .await
        {
            Ok(()) => failing = false,
            Err(error) if !std::mem::replace(&mut failing, true) => {
                log!("OOM scores: {error:#}");
            }
            Err(_) => {}
        }
        tokio::time::sleep(INTERVAL).await;
    }
}

struct Scored {
    execution: Option<Execution>,
    reach: Reach,
}

enum Reach {
    Marked,
    JobScope,
    /// A `shoal run` inside the command runs as an execution of its own, but
    /// takes its place too.
    ChildTree,
    Group(u32),
}

impl Agents {
    async fn score_for_oom(&self, daemon: &dyn Daemon) -> Result<()> {
        let turns = self.protection_turns().await;
        let order = self.stop_order(daemon, &turns).await;
        let entries = self.scored_entries(daemon, &order).await?;
        let ids: HashSet<ExecutionId> = (entries.iter())
            .filter_map(|entry| {
                entry
                    .execution
                    .as_ref()
                    .map(|execution| execution.id.clone())
            })
            .collect();
        let marked = self.inventories.scan_executions(ids).await?;
        let wrappers = self.wrappers().await?;
        let floor = oom::own_score()?;
        let scoring = move || {
            let keeps_floor = |process: &identity::Identity| {
                wrappers.contains(&(process.pid, process.birth.clone()))
                    || identity::runs_terminal_server(process)
            };
            let (wanted, failed) = wanted_scores(&entries, &marked, keeps_floor, floor);
            write_scores(wanted);
            failed.map_or(Ok(()), Err)
        };
        tokio::task::spawn_blocking(scoring).await?
    }

    /// A wrapper keeps Shoal's floor wherever it runs, as one that an agent's
    /// command started, which carries the agent's marker.
    async fn wrappers(&self) -> Result<Wrappers> {
        let executions = shoal_store::all_executions(&self.store.state())?;
        Ok((executions.into_iter())
            .filter_map(|execution| execution.wrapper)
            .map(|wrapper| (wrapper.pid, wrapper.birth))
            .collect())
    }

    async fn scored_entries(&self, daemon: &dyn Daemon, order: &StopOrder) -> Result<Vec<Scored>> {
        let jobs = daemon.jobs().job_executions().await?;
        let entries: Vec<(Option<ExecutionId>, Reach)> = (order.stops().iter())
            .map(|stop| match &stop.work {
                Work::Job => {
                    let space = stop.space.as_ref();
                    let runner = space.and_then(|space| jobs.get(space)).cloned();
                    (runner, Reach::JobScope)
                }
                Work::Run(id) => match self.agent_queue.measured_processes(id) {
                    Some(RunProcesses::Execution(execution)) => (Some(execution), Reach::ChildTree),
                    Some(RunProcesses::Group(group)) => (None, Reach::Group(group)),
                    None => (None, Reach::Marked),
                },
                Work::Demo(execution) | Work::Agent { execution, .. } => {
                    (Some(execution.clone()), Reach::Marked)
                }
            })
            .collect();
        let state = self.store.state();
        (entries.into_iter())
            .map(|(id, reach)| {
                let execution = match id {
                    Some(id) => shoal_store::find_execution(&state, &id)?,
                    None => None,
                };
                Ok(Scored { execution, reach })
            })
            .collect()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Found {
    Marked(identity::Identity),
    Scoped { pid: u32, scope: PathBuf },
}

impl Found {
    fn pid(&self) -> u32 {
        match self {
            Self::Marked(process) => process.pid,
            Self::Scoped { pid, .. } => *pid,
        }
    }

    /// Scores only a process with the same birth, or still in its scope, so a
    /// PID reused since takes no score.
    fn score(&self, score: i16) -> Result<()> {
        match self {
            Self::Marked(process) if identity::alive(process)? => {
                oom::set(process.pid, score)?;
            }
            Self::Marked(_) => {}
            Self::Scoped { pid, scope } => {
                oom::set_in_scope(*pid, scope, score)?;
            }
        }
        Ok(())
    }
}

type Wrappers = HashSet<(u32, String)>;

/// An entry later in the order, scored lower, wins a process two share. An
/// execution's wrapper may have inherited the score of the command that started
/// it, and a terminal server's end frees nothing, so each returns to Shoal's
/// `floor`. A job's scope that cannot be read takes no score, and the first
/// such failure comes with the rest.
fn wanted_scores(
    entries: &[Scored],
    marked: &[(ExecutionId, identity::Identity)],
    keeps_floor: impl Fn(&identity::Identity) -> bool,
    floor: i16,
) -> (Vec<(Found, i16)>, Option<anyhow::Error>) {
    let mut by_execution: HashMap<&ExecutionId, Vec<&identity::Identity>> = HashMap::new();
    for (execution, process) in marked {
        by_execution.entry(execution).or_default().push(process);
    }
    let mut wanted: HashMap<u32, (Found, i16)> = HashMap::new();
    let mut failed = None;
    for (entry, score) in entries.iter().zip(oom::scores(entries.len())) {
        if let Reach::Group(group) = entry.reach {
            let members = identity::group_processes(group).unwrap_or_default();
            wanted.extend(members.into_iter().map(|process| {
                let pid = process.pid;
                (pid, (Found::Marked(process), score))
            }));
        }
        let Some(execution) = &entry.execution else {
            continue;
        };
        let marked = by_execution.get(&execution.id).into_iter().flatten();
        let below = match entry.reach {
            Reach::ChildTree => child_tree(execution),
            _ => Vec::new(),
        };
        for process in marked.map(|process| (*process).clone()).chain(below) {
            let score = if keeps_floor(&process) { floor } else { score };
            wanted.insert(process.pid, (Found::Marked(process), score));
        }
        let job = matches!(entry.reach, Reach::JobScope);
        let Some(runner) = execution.child.as_ref().filter(|_| job) else {
            continue;
        };
        match job_scope(runner) {
            Ok(scoped) => wanted.extend(
                scoped
                    .into_iter()
                    .map(|found| (found.pid(), (found, score))),
            ),
            Err(error) => failed = failed.or(Some(error)),
        }
    }
    (wanted.into_values().collect(), failed)
}

fn child_tree(execution: &Execution) -> Vec<identity::Identity> {
    let Some(child) = &execution.child else {
        return Vec::new();
    };
    match identity::alive(child) {
        Ok(true) => identity::tree_processes(child.pid).unwrap_or_default(),
        _ => Vec::new(),
    }
}

/// The runner's own scope in the work slice, or its wrapper's where it could
/// start in none. None where it runs in no scope apart from the daemon, or
/// where its PID no longer names the runner, whose scope a process that reused
/// it would name instead.
fn job_scope(runner: &identity::Identity) -> Result<Vec<Found>> {
    if !identity::alive(runner)? {
        return Ok(Vec::new());
    }
    let Some(scope) = oom::scope_of(runner.pid)? else {
        return Ok(Vec::new());
    };
    oom::kill_as_group(&scope)?;
    Ok((oom::scope_processes(&scope)?.into_iter())
        .map(|pid| Found::Scoped {
            pid,
            scope: scope.clone(),
        })
        .collect())
}

fn write_scores(wanted: Vec<(Found, i16)>) {
    for (found, score) in wanted {
        let _ = found.score(score);
    }
}

#[cfg(test)]
mod tests;
