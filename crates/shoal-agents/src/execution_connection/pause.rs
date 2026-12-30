use anyhow::Result;
use shoal_daemon_base::events::{self, AgentEvent, EventKind};
use shoal_daemon_base::notifications::work_stopped;
use shoal_ids::{execution_ids::ExecutionId, space_ids::SpaceId};
use shoal_protocol::agent_ends::EndCause;
use shoal_store::Write;

use super::{Connected, agent_event};
use crate::Agents;
use crate::agent::Agent;
use crate::alerting::Alerting;
use crate::control::end_alerts::{self, decide::SpaceState};
use crate::control::{self, stops};
use crate::daemon::{Daemon, Records};
use crate::executions::StopRequest;
use crate::executions::decide;
use crate::follow_ups::FollowUps;
use crate::log;
use crate::model::{Protection, Space};
use crate::protocol::ScopeMemory;
use crate::saved_agents::pauses::Ending;

/// What a wrapper's pause reported, with the cause of the stop the daemon
/// sent it, if any.
pub(super) struct RecordedPause {
    pub(super) reported: Option<ScopeMemory>,
    pub(super) ended: Option<Ending>,
    pub(super) sent: Option<EndCause>,
}

/// The paused execution, as its pause's write names it.
struct Paused {
    space: Space,
    execution: ExecutionId,
    agent: Agent,
    /// Whether the agent's tool resumes a session.
    resume: bool,
}

/// What the pause's write reads before it begins, from outside the store,
/// with what it records the alert through.
struct ReadFirst {
    /// The stop the daemon asked of the tracked agent that the store could
    /// not record.
    tracked: Option<Option<StopRequest>>,
    /// The disk stop the relay sends agents before protection records it,
    /// between turns for an agent that was idle and ran no subagent.
    disk: Option<Protection>,
    /// The space waits on something that restores an asleep agent.
    waits: bool,
    recovery: bool,
    alerting: Alerting,
    records: std::sync::Arc<dyn Records>,
}

/// Record that the agent of `execution` stopped as its wrapper's `pause`
/// reports, with the alert of the protection stop the pause ends. The
/// signal that ended its session stopped it whatever the daemon sent, and
/// an OOM kill counts toward its backoff.
pub(super) async fn record_pause(
    agents: &Agents,
    daemon: &dyn Daemon,
    execution: &Connected,
    pause: RecordedPause,
) {
    let Some(agent) = &execution.agent else {
        return;
    };
    let (space, id) = (&execution.space.id, &execution.id);
    let oom_kills = pause.reported.map_or(0, |memory| memory.oom_kills);
    let ended = pause.ended.map(|ending| ending.cause(oom_kills));
    if ended == Some(EndCause::OomKill) {
        agents.count_oom_kill(space, id).await;
    }
    let stopped = AgentEvent {
        oom_kills,
        cause: ended.or(pause.sent),
        ..agent_event(agent, id, None)
    };
    let first = read_first(agents, daemon, execution).await;
    let paused = Paused {
        space: execution.space.clone(),
        execution: id.clone(),
        agent: agent.name.clone(),
        resume: execution.recover,
    };
    let recorded = (agents.store)
        .write(move |tx| {
            events::append_agent(tx, &paused.space.id, EventKind::AgentStopped, stopped)?;
            alert_stop(tx, &first, &paused)
        })
        .await;
    match recorded {
        Ok(follow_ups) => agents.follow_up(daemon, follow_ups).await,
        Err(error) => log!("pause of {id} in {space} not recorded: {error:#}"),
    }
}

/// What the pause of `execution` reads outside its write. What the space
/// waits on, read only for a stop between turns, counts as nothing when it
/// cannot be read, so the alert goes.
async fn read_first(agents: &Agents, daemon: &dyn Daemon, execution: &Connected) -> ReadFirst {
    let (space, id) = (&execution.space.id, &execution.id);
    let tracked = (agents.executions)
        .with_agent(id, |agent| agent.unrecorded_stop.clone())
        .await;
    let disk = signalled_disk_stop(agents, id).await;
    let stop = stops::get(&agents.store.state(), id).or_else(|| disk.clone());
    let waits = match stop.as_ref().is_some_and(end_alerts::reads_waits) {
        true => (restored_by_waiting(agents, daemon, space).await).unwrap_or_else(|error| {
            log!("what {space} waits on unavailable to its agent's stop alert: {error:#}");
            false
        }),
        false => false,
    };
    ReadFirst {
        tracked,
        disk,
        waits,
        recovery: agents.config.current().machine.overload.recovery.enabled,
        alerting: agents.alerting().await,
        records: agents.records.clone(),
    }
}

/// The disk stop signalled to the agents, as protection would stop the
/// agent of `id` for it in the turn protection reads.
async fn signalled_disk_stop(agents: &Agents, id: &ExecutionId) -> Option<Protection> {
    let signalled = agents.agent_queue.disk_stops().borrow().clone()?;
    let turns = agents.protection_turns().await;
    let turn = turns.get(id).map(|turn| turn.state);
    Some(control::restored_after(&signalled, turn))
}

/// Whether an update already waits for the asleep agent of `space`, or the
/// space waits on something that brings one.
async fn restored_by_waiting(
    agents: &Agents,
    daemon: &dyn Daemon,
    space: &SpaceId,
) -> Result<bool> {
    Ok(daemon.links().agent_updates_recorded(space).await?
        || agents.space_waits(daemon, space).await?)
}

/// Record the alert of the protection stop that `paused` ends, the disk
/// stop the relay sends included, unless a pause recorded it already. A
/// stop the store could not record has no record to mark, and alerts with
/// the one pause it asks for.
fn alert_stop(tx: &Write<'_>, first: &ReadFirst, paused: &Paused) -> Result<FollowUps> {
    let (space, id) = (&paused.space, &paused.execution);
    let mut records = decide::Records {
        tracked: first.tracked.clone(),
        ..super::records::recorded(&tx.state(), id, &space.id)?
    };
    let handoff_tried = (records.protection.as_ref())
        .is_some_and(|stop| !matches!(stop.cause, EndCause::DiskSpace { .. }));
    if let Some(protection) = first.disk.clone() {
        super::relay::apply_disk_stop(&mut records, protection);
    }
    if let Some(protection) = records.protection()
        && !stops::record_alert(tx, id, &protection)
    {
        return Ok(FollowUps::default());
    }
    let shown = shoal_store::spaces::shown(&tx.state(), &space.id);
    let pause = end_alerts::Pause {
        agent: &paused.agent,
        execution: id,
        space: &shown,
        records: &records,
        resume: paused.resume,
        recovery: first.recovery,
        handoff_tried,
    };
    let state = SpaceState {
        done: first.records.spaces().space_done(&tx.state(), &space.id),
        waits: first.waits,
        since_restore: crate::first_turns::take_since_restore(tx, &space.id),
    };
    let Some(alert) = end_alerts::pause_alert(&pause, state) else {
        return Ok(FollowUps::default());
    };
    let about = (&space.name, &space.id);
    let alerting = &first.alerting;
    let told = alerting.notify_space(tx, about, alert.kind, alert.message)?;
    let Some(stop) = (records.protection()).filter(|stop| protects_machine(&stop.cause)) else {
        return Ok(told);
    };
    let named = format!("{} ({shown})", space.name);
    let news = work_stopped(&paused.agent, (&space.id, named), &stop.cause);
    Ok(told.and(alerting.notify(tx, news)?))
}

/// Whether a stop for `cause` relieved this machine's memory or disk, which
/// makes it news of the machine too.
fn protects_machine(cause: &EndCause) -> bool {
    matches!(
        cause,
        EndCause::Pressure { .. } | EndCause::DiskSpace { .. }
    )
}

#[cfg(test)]
mod tests;
