//! Reconciling stopped agents whose executions became unknown, after a daemon
//! interruption or a stop that could not be proven. Once a wrapper is gone and
//! no process of its execution survives, its saved recovery record alone stands
//! for the agent. Survivors and incomplete evidence keep the execution, which
//! is checked again.
use crate::execution::recovery::RecordExt;
use shoal_daemon_base::slow_record;
use shoal_ids::execution_ids::ExecutionId;
use shoal_store::Write;
use std::{collections::HashSet, sync::Arc, time::Duration};

use anyhow::Result;

use crate::Agents;
use crate::execution::recovery::Record;
use crate::execution::recovery::Stage;
use crate::execution::recovery::record_path;
use crate::log;
use crate::model::Execution;
use crate::model::Space;
use crate::process::execution::Processes;
use crate::process::identity as process;
use crate::state::ExecutionState;
use shoal_daemon_base::alerts::AlertKind;
use shoal_store;

/// How often to look again at wrappers that were alive during a pass.
const WRAPPER_POLL_INTERVAL: Duration = Duration::from_secs(1);
/// How long to wait before repeating a pass that failed.
const RETRY_INTERVAL: Duration = Duration::from_secs(30);
/// How often to look again at executions whose processes survive.
const UNRESOLVED_RECHECK_INTERVAL: Duration = Duration::from_secs(30);

pub mod earlier_boot;
pub mod never_started;

use crate::daemon::{Daemon, Records};
use never_started::Unstarted;

/// An unknown execution of an agent whose stop saved a recovery record.
struct Interrupted {
    space: Space,
    execution: Execution,
    record: Record,
}

/// The unknown executions of present spaces, by what reconciles them.
#[derive(Default)]
struct Unknown {
    interrupted: Vec<Interrupted>,
    unstarted: Vec<Unstarted>,
    unreadable: Vec<Unreadable>,
}

/// An unknown execution whose saved recovery record cannot be read.
struct Unreadable {
    space: Space,
    execution: ExecutionId,
    error: anyhow::Error,
}

/// A wrapper that was alive during reconciliation, so it may still reattach
/// or report its exit.
pub struct Waiting {
    execution: ExecutionId,
    wrapper: process::Identity,
}

/// What a pass left for a later one.
#[derive(Default)]
pub struct Pending {
    pub waiting: Vec<Waiting>,
    /// Some execution kept surviving processes or incomplete evidence.
    pub unresolved: bool,
}

/// What reconciliation concluded for one interrupted agent.
#[derive(Debug, PartialEq)]
enum Outcome {
    Waiting,
    /// No process of the execution remains.
    Stopped,
    /// Processes survive or the evidence cannot prove that none do.
    Unresolved(String),
}

/// Reconcile at startup and whenever an execution becomes unknown or a pass
/// may conclude differently, repeating a pass that failed until one succeeds.
pub async fn run(agents: Arc<Agents>, daemon: Arc<dyn Daemon>) {
    reconcile(&agents, &*daemon, UNRESOLVED_RECHECK_INTERVAL).await
}

/// `run`, looking again at unresolved executions after `recheck`.
pub async fn reconcile(agents: &Agents, daemon: &dyn Daemon, recheck: Duration) {
    loop {
        let pending = reconcile_until_done(agents, daemon).await;
        tokio::select! {
            () = agents.signals.execution_unknown() => {}
            () = await_change(agents,pending, recheck) => {}
        }
    }
}

/// Resolves once a waiting wrapper exits or unresolved executions are due for
/// another look.
async fn await_change(agents: &Agents, pending: Pending, recheck: Duration) {
    let Pending {
        mut waiting,
        unresolved,
    } = pending;
    let recheck = async {
        if !unresolved {
            std::future::pending::<()>().await;
        }
        tokio::time::sleep(recheck).await;
    };
    let exited = async {
        while !waiting.is_empty() {
            tokio::time::sleep(WRAPPER_POLL_INTERVAL).await;
            waiting = still_unknown(agents, waiting).await;
            if waiting
                .iter()
                .any(|entry| !process::alive(&entry.wrapper).unwrap_or(true))
            {
                return;
            }
        }
        std::future::pending::<()>().await;
    };
    tokio::select! {
        () = recheck => {}
        () = exited => {}
    }
}

async fn reconcile_until_done(agents: &Agents, daemon: &dyn Daemon) -> Pending {
    loop {
        let result = {
            let _operation = agents.gates.operation().await;
            let reconciled = agents.reconcile_interrupted_agents(daemon);
            slow_record::pass("restart reconciliation", reconciled).await
        };
        match result {
            Ok(pending) => return pending,
            Err(error) => log!(
                "stopped agent reconciliation failed; retrying in {}s: {error:#}",
                RETRY_INTERVAL.as_secs()
            ),
        }
        tokio::time::sleep(RETRY_INTERVAL).await;
    }
}

/// A reattached wrapper reports to the daemon like any other. An entry whose
/// state cannot be read stays, so the next pass decides it.
async fn still_unknown(agents: &Agents, waiting: Vec<Waiting>) -> Vec<Waiting> {
    let mut unknown = Vec::with_capacity(waiting.len());
    for entry in waiting {
        match agents.execution_unknown(&entry.execution).await {
            Ok(false) => {}
            Ok(true) => unknown.push(entry),
            Err(error) => {
                log!("stopped agent reconciliation: {error:#}");
                unknown.push(entry);
            }
        }
    }
    unknown
}

impl Agents {
    /// Forget unknown executions of an earlier boot, of stopped agents
    /// whose processes are gone, keeping their recovery records, and of
    /// commands that never started, and notify about the stopped agents that
    /// remain uncertain.
    pub async fn reconcile_interrupted_agents(&self, daemon: &dyn Daemon) -> Result<Pending> {
        self.forget_earlier_boot(daemon).await?;
        let Unknown {
            interrupted,
            unstarted,
            unreadable,
        } = self.unknown_executions(daemon).await?;
        // Their wrappers saved those records with no daemon to tell.
        let saving = (interrupted.iter().map(|interrupted| &interrupted.space.id))
            .chain(unreadable.iter().map(|unreadable| &unreadable.space.id));
        for space in saving.collect::<HashSet<_>>() {
            self.record_saved(space).await;
        }
        for unreadable in &unreadable {
            self.notify_unreadable(daemon, unreadable).await;
        }
        let mut pending = Pending::default();
        let ids: HashSet<_> = (interrupted.iter().map(|i| i.execution.id.clone()))
            .chain(unstarted.iter().map(Unstarted::id))
            .collect();
        if ids.is_empty() {
            return Ok(pending);
        }
        let scan = process::scan(ids).await?;
        for interrupted in interrupted {
            self.reconcile_interrupted(daemon, interrupted, &scan, &mut pending)
                .await?;
        }
        for unstarted in unstarted {
            self.reconcile_unstarted(daemon, unstarted, &scan, &mut pending)
                .await?;
        }
        Ok(pending)
    }

    /// Forget the stopped agent of `interrupted` once `scan` and its process
    /// identities prove it stopped, adding to `pending` what a later pass
    /// decides.
    async fn reconcile_interrupted(
        &self,
        daemon: &dyn Daemon,
        interrupted: Interrupted,
        scan: &process::Scan,
        pending: &mut Pending,
    ) -> Result<()> {
        let inspected =
            (self.inspect_unknown(&interrupted.space, &interrupted.execution, scan)).await;
        let outcome = match inspected {
            Ok(processes) => assess(&interrupted, &processes),
            Err(error) => Outcome::Unresolved(format!("process inspection failed: {error:#}")),
        };
        match outcome {
            Outcome::Waiting => pending.waiting.extend(interrupted.waiting()),
            Outcome::Stopped => self.forget_stopped_agent(daemon, &interrupted).await?,
            Outcome::Unresolved(issue) => {
                pending.unresolved = true;
                self.notify_unresolved(daemon, &interrupted, &issue).await;
            }
        }
        Ok(())
    }

    /// The processes of `execution` in `space`, from `scan`.
    async fn inspect_unknown(
        &self,
        space: &Space,
        execution: &Execution,
        scan: &process::Scan,
    ) -> Result<Processes> {
        let directory = self.space_directory(space).await?;
        let agents = self.agent_wrappers().await?;
        Processes::inspect(execution, &directory, scan, &agents).await
    }

    /// The unknown executions of present spaces: those with a saved
    /// recovery record, those that never started a command, which have
    /// neither a record nor a recorded child or process group, and those
    /// whose record cannot be read.
    async fn unknown_executions(&self, daemon: &dyn Daemon) -> Result<Unknown> {
        let mut unknown = Unknown::default();
        for space in daemon.spaces().present_spaces().await? {
            let id = space.id.clone();
            let executions = self
                .store
                .read(move |db| shoal_store::executions(db, &id))
                .await?;
            for execution in executions {
                if execution.state != ExecutionState::Unknown {
                    continue;
                }
                let path = record_path(&self.paths, &space.id, &execution.id);
                match Record::load(&path) {
                    Ok(Some(record)) => unknown.interrupted.push(Interrupted {
                        space: space.clone(),
                        execution,
                        record,
                    }),
                    Ok(None) => unknown
                        .unstarted
                        .extend(Unstarted::of(space.clone(), execution)),
                    Err(error) => unknown.unreadable.push(Unreadable {
                        space: space.clone(),
                        execution: execution.id,
                        error,
                    }),
                }
            }
        }
        Ok(unknown)
    }

    async fn forget_stopped_agent(
        &self,
        daemon: &dyn Daemon,
        interrupted: &Interrupted,
    ) -> Result<()> {
        self.keep_stopped_turn(&interrupted.execution.id, None)
            .await;
        let (id, records) = (interrupted.execution.id.clone(), self.records.clone());
        let forgotten = (self.store)
            .write(move |tx| forget_unknown_execution(tx, &*records, &id))
            .await?;
        if let Some(Some(space)) = &forgotten {
            daemon.links().settle_agent(space);
        }
        if forgotten.is_some() {
            log!(
                "reconciled stopped {} in {}",
                interrupted.record.agent,
                &interrupted.space.name
            );
        }
        Ok(())
    }

    async fn notify_unresolved(&self, daemon: &dyn Daemon, interrupted: &Interrupted, issue: &str) {
        let Interrupted {
            space,
            execution,
            record,
        } = interrupted;
        let reason = record
            .stop_reason
            .as_deref()
            .map_or(String::new(), |reason| format!(" ({reason})"));
        daemon.alerts().notify_space(&space.name, &space.id,
            AlertKind::RecoveryBlocked,
            format!(
                "{} stopped{reason}, but its execution {} is not proven stopped: {issue}; Shoal reconciles it once those processes exit, or stop them with shoal stop {}; then run shoal resume {} --execution {}",
                record.agent, execution.id, space.number, space.number, execution.id
            ),
        )
        .await;
    }

    async fn notify_unreadable(&self, daemon: &dyn Daemon, unreadable: &Unreadable) {
        let Unreadable {
            space,
            execution,
            error,
        } = unreadable;
        daemon.alerts().notify_space(&space.name, &space.id,
            AlertKind::RecoveryBlocked,
            format!(
                "The recovery record of execution {execution} cannot be read: {error:#}; check or remove {}",
                crate::execution::recovery::record_path(&self.paths, &space.id, execution).display()
            ),
        )
        .await;
    }

    async fn execution_unknown(&self, id: &ExecutionId) -> Result<bool> {
        let id = id.to_owned();
        let execution = self
            .store
            .read(move |db| shoal_store::find_execution(db, &id))
            .await?;
        Ok(execution.is_some_and(|execution| execution.state == ExecutionState::Unknown))
    }
}

impl Interrupted {
    fn waiting(&self) -> Option<Waiting> {
        Some(Waiting {
            execution: self.execution.id.clone(),
            wrapper: self.execution.wrapper.clone()?,
        })
    }
}

fn assess(interrupted: &Interrupted, processes: &Processes) -> Outcome {
    if processes.wrapper.is_some() {
        return Outcome::Waiting;
    }
    if let Some(issue) = processes.completion_issue() {
        return Outcome::Unresolved(issue);
    }
    // The daemon forgets a stopped agent's child only after its wrapper
    // reports the stop and the process inventory confirms it.
    let paused =
        interrupted.record.stage == Some(Stage::Stopped) && interrupted.execution.wrapper.is_some();
    if processes.launch_recorded || paused {
        Outcome::Stopped
    } else {
        Outcome::Unresolved("its process identity is incomplete".into())
    }
}

/// Delete the execution `id` while it is unknown, recording its agent's end
/// for its space. Returns, once deleted, the space whose agent it ran, if
/// it ran one.
fn forget_unknown_execution(
    tx: &Write<'_>,
    records: &dyn Records,
    id: &ExecutionId,
) -> Result<Option<Option<shoal_ids::space_ids::SpaceId>>> {
    let space = crate::executions::agent_execution_space(tx, id)?;
    let deleted = tx.execute(
        "DELETE FROM executions WHERE id=?1 AND state=?2",
        rusqlite::params![id, ExecutionState::Unknown],
    )? == 1;
    if !deleted {
        return Ok(None);
    }
    if let Some(space) = &space {
        records.links().agent_ended(tx, space)?;
    }
    Ok(Some(space))
}

#[cfg(test)]
mod tests;
