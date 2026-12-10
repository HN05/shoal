//! The end of a connected execution: the daemon stops what the command
//! left running and scans for survivors, each in its recorded completion
//! step, then records the end in one transaction as [`exit::exit`] decides
//! from what that transaction reads, and follows it up once it commits.
use anyhow::Result;
use shoal_core::env::Environment;
use shoal_daemon_base::alerts::AlertKind;
use shoal_daemon_base::events::{self, AgentEvent, EventKind};
use shoal_ids::{
    agent_session_ids::AgentSessionId, execution_ids::ExecutionId, space_ids::SpaceId,
};
use shoal_protocol::executions::TrackedAgent;
use shoal_store::Write;
use tokio::sync::OwnedRwLockReadGuard;

use super::{Connected, Controls, agent_event};
use crate::Agents;
use crate::daemon::{Daemon, Records};
use crate::executions::completion::{self, Completed, ExecutionEnd};
use crate::executions::decide::exit::{
    self, AgentEnd, EndKind, ExitDecision, ExitRecords, Reported,
};
use crate::executions::decide::{self, Ending, Exit};
use crate::follow_ups::FollowUps;
use crate::model::Space;
use crate::protocol::Control;
use crate::state::ExecutionState;

/// How a connection ended: the reported end or the connection's failure,
/// and whether the end is a stop's.
pub(super) struct Outcome {
    pub(super) result: Result<Exit>,
    pub(super) stopped: bool,
}

/// Verify and record the execution's end, tell the user about agent exits,
/// and acknowledge the wrapper. An agent whose restart continues in a new
/// wrapper did not exit: that wrapper starts once this one is acknowledged.
pub(super) async fn finish(
    agents: &Agents,
    daemon: &dyn Daemon,
    execution: Connected,
    controls: Controls,
    outcome: Outcome,
    _operation: OwnedRwLockReadGuard<()>,
) -> Result<()> {
    let Outcome { result, stopped } = outcome;
    let id = &execution.id;
    if let Some(memory) = execution.connection.ending.memory.last() {
        daemon.memory().record_scope_memory(id, memory).await;
    }
    // A demo's viewer that spawns from here on would outlive the final
    // inventory, so its spawn waits, then finds the execution completing.
    let spawning = daemon.viewers().viewer_spawn_lock(id);
    let spawning = spawning.lock().await;
    let exit = result.as_ref().ok().map(|exit| (exit, stopped));
    let ended = record_end(agents, daemon, &execution, exit).await?;
    drop(spawning);
    daemon.viewers().end_viewer(id);
    ended.follow(agents, daemon, &controls).await?;
    result.map(|_| ())
}

/// Verify the end of `execution`, which reported `exit`, a stop's when its
/// flag says so, or lost its connection, and record it.
async fn record_end(
    agents: &Agents,
    daemon: &dyn Daemon,
    execution: &Connected,
    exit: Option<(&Exit, bool)>,
) -> Result<Ended> {
    let exiting = Exiting::of(agents, execution, exit);
    let preparation = exit::preparation(&exiting.facts, &exiting.ending, exiting.reported());
    let id = &execution.id;
    let code = daemon.demos().reported_end(id, exiting.code()).await;
    let issue = verify(agents, daemon, id, code, preparation.stop_survivors).await?;
    let complete = issue.is_none();
    agents.prepare_completion(daemon, id, complete).await;
    let admission = hold_admission(agents, id, preparation.admission).await;
    let exiting = Exiting {
        complete,
        gated: admission.is_some(),
        ..exiting
    };
    let end = agents.execution_end(id, execution.kind, code, issue);
    commit(agents, daemon, exiting, end).await
}

/// Hold the agent queue's admission when `needed`, for the end of `id`. A
/// gate the store cannot claim is logged, and the end queues nothing.
async fn hold_admission(
    agents: &Agents,
    id: &ExecutionId,
    needed: bool,
) -> Option<shoal_daemon_base::claims::Claim> {
    if !needed {
        return None;
    }
    let claimed = agents.claim_admission().await;
    claimed
        .inspect_err(|error| crate::log!("agent queue gate not held for {id}: {error:#}"))
        .ok()
}

/// Record `exiting`'s end, with its execution's completion `end`, in one
/// transaction under the connections lock, then follow up the completion.
async fn commit(
    agents: &Agents,
    daemon: &dyn Daemon,
    exiting: Exiting,
    end: ExecutionEnd,
) -> Result<Ended> {
    let id = exiting.id.clone();
    let tracked = (agents.executions)
        .with_agent(&id, |agent| agent.unrecorded_stop.clone())
        .await;
    let connections = agents.executions.connections().await;
    let records = agents.records.clone();
    let (ended, completed) = (agents.store)
        .write(move |tx| record(tx, &*records, exiting, tracked, &end))
        .await?;
    let complete = ended.exiting.complete;
    (agents.follow_completion(daemon, &id, connections, completed, complete)).await;
    Ok(ended)
}

/// Stop what the command left running when `stop_survivors`, then scan for
/// what is left of execution `id`, which reported `code`, each in its
/// recorded completion step. Returns what keeps its processes from being
/// proven stopped, if anything does.
async fn verify(
    agents: &Agents,
    daemon: &dyn Daemon,
    id: &ExecutionId,
    code: Option<i32>,
    stop_survivors: bool,
) -> Result<Option<String>> {
    let cleared = match stop_survivors {
        true => {
            let step = ExecutionState::StoppingSurvivors;
            agents.record_completion_step(id, step).await;
            agents.stop_exited_processes(daemon, id).await
        }
        false => None,
    };
    // The record goes with the execution, so a start waiting on it learns
    // from the daemon that its command never ran.
    daemon.demos().demo_execution_ending(id).await;
    (agents.record_completion_step(id, ExecutionState::Verifying)).await;
    agents.verify_execution_end(daemon, id, code, cleared).await
}

/// What the end's transaction reads besides the records.
struct Exiting {
    id: ExecutionId,
    facts: decide::Execution,
    ending: Ending,
    /// The wrapper's reported exit; none when the connection failed.
    exit: Option<Exit>,
    stopped: bool,
    /// The scan proved the execution's processes stopped.
    complete: bool,
    space: Space,
    agent: Option<TrackedAgent>,
    /// The end holds the agent queue's admission, which a requeue needs.
    gated: bool,
    /// The daemon's inherited environment, which a requeued restore starts
    /// with.
    inherited: Environment,
}

impl Exiting {
    /// The end of `execution`, which reported `exit` or lost its
    /// connection, before its scan.
    fn of(agents: &Agents, execution: &Connected, exit: Option<(&Exit, bool)>) -> Self {
        Self {
            id: execution.id.clone(),
            facts: decide::Execution {
                kind: execution.kind,
                agent: execution.agent.is_some(),
                recover: execution.recover,
                reattach: execution.reattach,
                hears_restore_waits: execution.hears_restore_waits,
            },
            ending: execution.connection.ending.clone(),
            exit: exit.map(|(exit, _)| exit.clone()),
            stopped: exit.is_some_and(|(_, stopped)| stopped),
            complete: false,
            space: execution.space.clone(),
            agent: execution.agent.clone(),
            gated: false,
            inherited: agents.config.inherited().clone(),
        }
    }

    /// The exit code the wrapper reported.
    fn code(&self) -> Option<i32> {
        self.exit.as_ref().map(|exit| exit.code)
    }

    fn reported(&self) -> Reported<'_> {
        match &self.exit {
            Some(exit) => Reported::Exit {
                exit,
                stopped: self.stopped,
            },
            None => Reported::Lost,
        }
    }
}

/// An end that committed, with what follows it.
struct Ended {
    exiting: Exiting,
    decision: ExitDecision,
    space_done: bool,
}

/// Decide the end of `exiting` from what `tx` holds, with the stop the
/// daemon keeps as `tracked` since the store could not record it, then
/// record it with the completion `end`. Returns the completion beside it.
fn record(
    tx: &Write<'_>,
    records: &dyn Records,
    exiting: Exiting,
    tracked: Option<Option<crate::executions::StopRequest>>,
    end: &ExecutionEnd,
) -> Result<(Ended, (Completed, FollowUps))> {
    let (id, space) = (&exiting.id, &exiting.space.id);
    let held = ExitRecords {
        records: decide::Records {
            tracked,
            ..super::records::recorded(&tx.read(), id, space)?
        },
        space_done: records.spaces().space_done(&tx.read(), space)?,
        takes_restore: exiting.gated && shoal_store::require_ready_space(tx, space).is_ok(),
    };
    // Its last session keeps the turn it ended in, which goes with its
    // record.
    let turn = crate::turn_state::reported_by_execution(&tx.state(), id);
    let decision = exit::exit(
        &exiting.facts,
        &exiting.ending,
        exiting.reported(),
        exiting.complete,
        &held,
    );
    if decision.end_restore {
        crate::queue::restores::end_restore(tx, id)?;
    }
    // Read before the completion forgets the execution with its session.
    let session = crate::saved_agents::sessions::continued(&tx.state(), id).session;
    let (completed, follow_ups) = completion::record_completion(tx, records, end)?;
    if let (Some(agent), Some(session)) = (&exiting.agent, &session) {
        record_usage_end(tx, records, (space, session), (agent, id))?;
    }
    let applied = match &exiting.agent {
        Some(agent) => apply(tx, &exiting, agent, &decision, turn)?,
        None => FollowUps::default(),
    };
    let ended = Ended {
        exiting,
        decision,
        space_done: held.space_done,
    };
    Ok((ended, (completed, follow_ups.and(applied))))
}

/// Record for usage that `agent`, which ran `session` of the space
/// `space` as the execution `id`, ended. An end that keeps the execution,
/// as one whose connection was lost leaves it unknown, records nothing: the
/// agent may still run.
fn record_usage_end(
    tx: &Write<'_>,
    records: &dyn Records,
    (space, session): (&SpaceId, &AgentSessionId),
    (agent, id): (&TrackedAgent, &ExecutionId),
) -> Result<()> {
    if shoal_store::find_execution(&tx.state(), id)?.is_none() {
        (records.usage()).agent_ended(tx, (space, session), (&agent.name, id));
    }
    Ok(())
}

/// Record what `decision` decides of `agent`'s end, after its execution's
/// completion. The handoff goes before the session ends, since discarding
/// it forgets every row of the execution, the last session too.
fn apply(
    tx: &Write<'_>,
    exiting: &Exiting,
    agent: &TrackedAgent,
    decision: &ExitDecision,
    turn: Option<crate::state::AgentState>,
) -> Result<FollowUps> {
    use crate::saved_agents::rows;
    let (space, id) = (&exiting.space, &exiting.id);
    let mut follow_ups = FollowUps::default();
    if decision.discard_handoff {
        follow_ups = follow_ups.and(rows::forget_tracked(tx, id)?);
    }
    if let Some(session) = decision.session {
        let ended = crate::control::end_agent_session(tx, (&space.id, id), agent, session, turn)?;
        follow_ups = follow_ups.and(ended);
    }
    if decision.release_restore {
        follow_ups = follow_ups.and(rows::release_with_execution(tx, id)?);
    }
    if let Some(failed) = &decision.restore_failed {
        let event = agent_event(agent, id, Some(failed.exit.code));
        events::append_restore_failed(tx, &space.id, event, failed.exit.error.as_deref())?;
        if failed.requeue {
            let inherited = &exiting.inherited;
            let queued = crate::queue::stopped::requeue_failed_restore(
                tx,
                space,
                &agent.name,
                id,
                inherited,
            )?;
            follow_ups = follow_ups.and(queued);
        }
    }
    if let Some(end) = &decision.end {
        let (kind, event) = end_event(agent, id, end);
        events::append_agent(tx, &space.id, kind, event)?;
    }
    Ok(follow_ups)
}

/// The space log's event of `agent`'s `end` as `id`. A stop's event records
/// no exit code.
fn end_event(agent: &TrackedAgent, id: &ExecutionId, end: &AgentEnd) -> (EventKind, AgentEvent) {
    let (kind, code, cause) = match &end.kind {
        EndKind::Stopped { cause } => (EventKind::AgentStopped, None, cause.clone()),
        EndKind::Exited { code } => (EventKind::AgentExited, *code, None),
    };
    let event = AgentEvent {
        oom_kills: end.oom_kills,
        cause,
        ..agent_event(agent, id, code)
    };
    (kind, event)
}

impl Ended {
    /// Run what the decision follows the end with: the alerts, the
    /// wrapper's acknowledgement, a restart's new wrapper and the agent's
    /// exit hook. Fails when the acknowledgement did not reach the wrapper.
    async fn follow(
        &self,
        agents: &Agents,
        daemon: &dyn Daemon,
        controls: &Controls,
    ) -> Result<()> {
        let (exiting, decision) = (&self.exiting, &self.decision);
        let (space, id) = (&exiting.space, &exiting.id);
        if let Some(agent) = &exiting.agent {
            daemon.usage().record_exit(&space.id);
            self.alert(agents, daemon, agent).await;
        }
        let acknowledged = match decision.acknowledge {
            Some(complete) => controls.send(&Control::Finished { complete }).await,
            None => Ok(()),
        };
        if let Some(finished) = decision.renew {
            (agents.restart_in_new_wrapper(daemon, space, id, finished)).await;
        }
        // A bounded hook can outlast the wrapper's acknowledgement deadline.
        if let Some(agent) = exiting.agent.as_ref().filter(|_| decision.post_exit) {
            let (code, complete) = (exiting.code(), exiting.complete);
            (agents.post_agent_exit(daemon, space, &agent.name, code, complete)).await;
        }
        acknowledged
    }

    /// Tell the space's coordinator, or the user, how `agent` ended, as the
    /// decision says.
    async fn alert(&self, agents: &Agents, daemon: &dyn Daemon, agent: &TrackedAgent) {
        let (space, decision) = (&self.exiting.space, &self.decision);
        if let Some(failed) = decision
            .restore_failed
            .as_ref()
            .filter(|failed| failed.requeue)
        {
            let (code, error) = (failed.exit.code, failed.exit.error.as_deref());
            let message = crate::queue::stopped::failed_restore_message(&agent.name, code, error);
            let kind = AlertKind::AgentExited;
            (daemon.alerts())
                .notify_space(&space.name, &space.id, kind, message)
                .await;
        }
        if let Some(end) = &decision.end {
            let at = (space, &self.exiting.id);
            (agents.notify_agent_exit(daemon, at, &agent.name, end, self.space_done)).await;
        }
    }
}
