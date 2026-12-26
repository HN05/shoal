//! Reconciling stopped agents whose executions became unknown, after a daemon
//! interruption or a stop that could not be proven. Once a wrapper is gone and
//! no process of its execution survives, its saved recovery record alone stands
//! for the agent. Survivors and incomplete evidence keep the execution, which
//! is checked again.
use shoal_ids::execution_ids::ExecutionId;
use shoal_protocol::agent_ends::EndCause;
use shoal_selectors::Selector;
use shoal_store::Write;
use std::{collections::HashSet, sync::Arc, time::Duration};

use anyhow::Result;

use crate::Agents;
use crate::execution::recovery::Record;
use crate::execution::recovery::SavedValue;
use crate::execution::recovery::Stage;
use crate::follow_ups::{Call, FollowUps};
use crate::log;
use crate::model::Execution;
use crate::model::Space;
use crate::process::execution::Processes;
use crate::process::identity as process;
use crate::restarts::failures::Failures;
use crate::state::ExecutionState;
use shoal_daemon_base::alerts::AlertKind;
use shoal_store;

/// How often to look again at wrappers that were alive during a pass.
pub(crate) const WRAPPER_POLL_INTERVAL: Duration = Duration::from_secs(1);
/// How long to wait before repeating a pass that failed.
const RETRY_INTERVAL: Duration = Duration::from_secs(30);
/// How often to look again at executions whose processes survive.
const UNRESOLVED_RECHECK_INTERVAL: Duration = Duration::from_secs(30);
/// How long a stop an earlier daemon left unfinished waits for the wrappers
/// that outlived it to reattach.
pub(crate) const REATTACH_WINDOW: Duration = Duration::from_secs(60);

pub mod earlier_boot;
pub mod never_started;

use crate::daemon::{Daemon, Records};
use never_started::Unstarted;

/// An unknown execution of an agent whose stop saved a recovery record, or
/// whose wrapper ended without reporting its stop, which saved none yet.
struct Interrupted {
    space: Space,
    execution: Execution,
    record: Record,
    /// The record is saved, rather than made for an agent that saved none.
    saved: bool,
}

/// The unknown executions of present spaces, by what reconciles them.
#[derive(Default)]
struct Unknown {
    interrupted: Vec<Interrupted>,
    unstarted: Vec<Unstarted>,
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
            agents
                .slow_record
                .pass("restart reconciliation", reconciled)
                .await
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
    /// Wait, until [`REATTACH_WINDOW`] after `since` at most, until no
    /// unknown execution's wrapper still runs: each has reattached or ended,
    /// so a stop that follows reaches the agents over their wrappers, which
    /// save them, rather than ending their processes.
    pub async fn await_reattachment(&self, since: tokio::time::Instant) {
        let deadline = since + REATTACH_WINDOW;
        while self.wrappers_to_reattach() && tokio::time::Instant::now() < deadline {
            tokio::time::sleep(WRAPPER_POLL_INTERVAL).await;
        }
    }

    /// Whether an unknown execution's wrapper still runs; none that can be
    /// read does not.
    fn wrappers_to_reattach(&self) -> bool {
        let executions = shoal_store::all_executions(&self.store.state());
        let executions = executions.unwrap_or_else(|error| {
            log!("executions unreadable while wrappers reattach: {error:#}");
            Vec::new()
        });
        (executions.iter())
            .filter(|execution| execution.state == ExecutionState::Unknown)
            .filter_map(|execution| execution.wrapper.as_ref())
            .any(|wrapper| process::alive(wrapper).unwrap_or(true))
    }

    /// Forget unknown executions of an earlier boot, of stopped agents
    /// whose processes are gone, keeping their recovery records, and of
    /// commands that never started, and notify about the stopped agents that
    /// remain uncertain.
    pub async fn reconcile_interrupted_agents(&self, daemon: &dyn Daemon) -> Result<Pending> {
        self.mark_unrecorded_ends_unknown().await?;
        self.forget_earlier_boot(daemon).await?;
        let Unknown {
            interrupted,
            unstarted,
        } = self.unknown_executions(daemon).await?;
        let mut pending = Pending::default();
        let ids: HashSet<_> = (interrupted.iter().map(|i| i.execution.id.clone()))
            .chain(unstarted.iter().map(Unstarted::id))
            .collect();
        if ids.is_empty() {
            return Ok(pending);
        }
        let scan = self.inventories.scan(ids).await?;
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

    /// Mark unknown the executions whose end the store refused, which no
    /// wrapper reattaches to meanwhile.
    async fn mark_unrecorded_ends_unknown(&self) -> Result<()> {
        let mut connections = self.executions.connections().await;
        let unrecorded = connections.unrecorded_ends();
        if unrecorded.is_empty() {
            return Ok(());
        }
        let ids = unrecorded.clone();
        (self.store)
            .write(move |tx| {
                for id in &ids {
                    crate::executions::lifecycle::mark_unknown(tx, id)?;
                }
                Ok(())
            })
            .await?;
        connections.forget_unrecorded(&unrecorded);
        Ok(())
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
            (self.inspect_unknown(daemon, &interrupted.space, &interrupted.execution, scan)).await;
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
        daemon: &dyn Daemon,
        space: &Space,
        execution: &Execution,
        scan: &process::Scan,
    ) -> Result<Processes> {
        let directory = self.space_directory(daemon, space).await?;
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
            let executions = shoal_store::executions(&self.store.state(), &space.id)?;
            for execution in executions {
                if execution.state != ExecutionState::Unknown {
                    continue;
                }
                let saved = self.saved_of(&execution.id).await?;
                let record = saved.and_then(|(_, entry)| match entry.value {
                    SavedValue::Stopped(record) => Some(*record),
                    _ => None,
                });
                match record {
                    Some(record) => unknown.interrupted.push(Interrupted {
                        space: space.clone(),
                        execution,
                        record,
                        saved: true,
                    }),
                    None if execution.child.is_none() && execution.group_id.is_none() => {
                        unknown
                            .unstarted
                            .extend(Unstarted::of(space.clone(), execution));
                    }
                    None => {
                        let unreported = self.unreported(&space, execution).await?;
                        unknown.interrupted.extend(unreported);
                    }
                }
            }
        }
        Ok(unknown)
    }

    /// The agent of `execution`, which started its command and saved no
    /// record, as an interrupted one whose wrapper ended unreported; none for
    /// an execution that ran no agent.
    async fn unreported(&self, space: &Space, execution: Execution) -> Result<Option<Interrupted>> {
        let record = self
            .unsaved_agent_record(&execution, &EndCause::Unreported)
            .await?;
        Ok(record.map(|record| Interrupted {
            space: space.clone(),
            execution,
            record,
            saved: false,
        }))
    }

    /// Save the agent `execution` ran, which a stop for `cause` ended
    /// without its wrapper reporting it, for `shoal resume`, unless it saved
    /// something already.
    pub(crate) async fn save_unreported_stop(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        execution: &Execution,
        cause: &EndCause,
    ) -> Result<()> {
        if self.saved_of(&execution.id).await?.is_some() {
            return Ok(());
        }
        match self.unsaved_agent_record(execution, cause).await? {
            Some(record) => self.save_for_resume(daemon, execution, record).await,
            None => Ok(()),
        }
    }

    /// Save `record` of the agent `execution` ran, whose wrapper ended
    /// without saving it, for `shoal resume` alone: the daemon cannot tell
    /// that end from its user quitting the agent.
    async fn save_for_resume(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        execution: &Execution,
        record: Record,
    ) -> Result<()> {
        let (space, id) = (execution.space_id.clone(), execution.id.clone());
        let place = execution.origin.clone();
        let inherited = self.config.inherited().clone();
        (self.write_saved(daemon, move |tx| {
            let ended = (place, &inherited);
            let follow_ups = earlier_boot::save_ended(tx, (&space, &id), ended, record, false)?;
            Ok(((), follow_ups))
        }))
        .await
    }

    async fn forget_stopped_agent(
        &self,
        daemon: &dyn Daemon,
        interrupted: &Interrupted,
    ) -> Result<()> {
        if !interrupted.saved {
            let record = interrupted.record.clone();
            self.save_for_resume(daemon, &interrupted.execution, record)
                .await?;
        }
        self.keep_stopped_turn(daemon, &interrupted.execution.id, None)
            .await;
        let (id, records) = (interrupted.execution.id.clone(), self.records.clone());
        let inherited = self.config.inherited().clone();
        let failures = self.restarts.failures.clone();
        let forgotten = self
            .write_saved(daemon, move |tx| {
                forget_unknown_execution(tx, (&*records, &inherited, &failures), &id)
            })
            .await?;
        if forgotten {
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
            ..
        } = interrupted;
        let reason = (record.cause.as_ref()).map_or(String::new(), |cause| format!(" ({cause})"));
        self.follow_up(daemon,FollowUps::notify_space(&space.name, &space.id,
            AlertKind::RecoveryBlocked,
            format!(
                "{} stopped{reason}. Shoal cannot confirm that execution {} ended ({issue}). Wait for the remaining processes to exit or run shoal stop {}. Then run shoal resume {} --execution {}",
                record.agent, execution.id, Selector::from(space.number), Selector::from(space.number), execution.id
            ),
        )).await;
    }

    async fn execution_unknown(&self, id: &ExecutionId) -> Result<bool> {
        let id = id.to_owned();
        let execution = shoal_store::find_execution(&self.store.state(), &id)?;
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

/// Forget the unknown execution `id`, whose wrapper is gone, leaving a
/// restore it waited to carry out to the agent queue, which starts it from
/// a terminal that inherited `inherited`.
fn forget_unknown_execution(
    tx: &Write<'_>,
    (records, inherited, failures): (&dyn Records, &shoal_core::env::Environment, &Failures),
    id: &ExecutionId,
) -> Result<(bool, FollowUps)> {
    let execution = shoal_store::find_execution(&tx.state(), id)?;
    let session = crate::saved_agents::sessions::continued(&tx.state(), id).session;
    if !crate::executions::lifecycle::forget(tx, id, Some(ExecutionState::Unknown))? {
        return Ok((false, FollowUps::default()));
    }
    let queued = crate::saved_agents::rows::leave_lost_wait_to_queue(tx, id, inherited)?;
    let released = crate::saved_agents::rows::release_with_execution(tx, id)?
        .and(crate::restarts::record::wrapper_lost(tx, id, failures)?)
        .and(queued);
    let Some((space, agent)) = execution.and_then(|execution| {
        let agent = execution.agent?;
        Some((execution.space_id, agent))
    }) else {
        return Ok((true, released));
    };
    records.links().agent_ended(tx, &space)?;
    if let Some(session) = &session {
        crate::usage::record_end(tx, records.usage(), (&space, session), (&agent, id))?;
    }
    Ok((
        true,
        released
            .and(FollowUps::settle(&space))
            .and(FollowUps::call(Call::RecordExit(space))),
    ))
}

#[cfg(test)]
mod tests;
