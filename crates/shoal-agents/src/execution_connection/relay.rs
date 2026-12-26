//! The connection's loop: it reads each event, has
//! [`decide`](crate::executions::decide::decide) decide it over what the
//! execution's records hold, and runs the steps the decision returns,
//! whose results arrive as the next events.
mod steps;

use std::collections::VecDeque;
use std::future::Future;
use std::pin::Pin;

use anyhow::Result;
use shoal_daemon_base::slow_record::{Timing, Unit};
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::slow_units::UnitKind;
use tokio::sync::{OwnedRwLockReadGuard, mpsc, watch};

use super::keepalive::keeping_alive;
use super::{Connected, Controls, Ended};
use crate::Agents;
use crate::daemon::Daemon;
use crate::execution_recovery::{self, Restore};
use crate::executions::decide::{self, Connection, Decision, End, Event, Records, Slot, Task};
use crate::protocol::ExecutionEvent;

type Pending<'a, T> = Option<Pin<Box<dyn Future<Output = T> + Send + 'a>>>;

/// What the loop reads and changes besides the execution.
pub(super) struct Relay<'a> {
    pub(super) agents: &'a Agents,
    pub(super) daemon: &'a dyn Daemon,
    pub(super) controls: &'a Controls,
    pub(super) wants_reports: &'a watch::Sender<bool>,
    pub(super) incoming: &'a mut mpsc::Receiver<Result<ExecutionEvent>>,
    /// What holds back a daemon update.
    pub(super) hold: &'a mut Option<OwnedRwLockReadGuard<()>>,
}

pub(super) struct LastEvent {
    pub(super) result: Result<Ended>,
    pub(super) timing: Timing,
}

/// Decide each event of `execution` and run its steps until the wrapper
/// reports its exit or detaches for a daemon shutdown.
pub(super) async fn relay(relay: Relay<'_>, execution: &mut Connected) -> Result<LastEvent> {
    let Relay {
        agents,
        daemon,
        controls,
        wants_reports,
        incoming,
        hold,
    } = relay;
    let facts = decide::Execution {
        kind: execution.kind,
        agent: execution.agent.is_some(),
        recover: execution.recover,
        reattach: execution.reattach,
        hears_restore_waits: execution.hears_restore_waits,
    };
    let (id, space) = (execution.id.clone(), execution.space.id.clone());
    let restore = Restore {
        agents,
        daemon,
        execution_id: &id,
        workspace_id: &space,
    };
    let mut sources = Sources {
        agents,
        incoming,
        disk: agents.agent_queue.disk_stops(),
        pending: VecDeque::new(),
        task: None,
        wake: None,
    };
    if let Some(pause) = execution.continues_wait.take() {
        sources.pending.push_back(Event::ReattachedWaiting(pause));
    }
    let mut steps = Steps {
        agents,
        daemon,
        controls,
        wants_reports,
        hold,
        restore,
        execution,
    };
    loop {
        let event = sources.next(steps.execution).await?;
        let unit = Unit::new(UnitKind::Event, name(&event)).acting_for(Some(space.clone()));
        let mut timing = unit.start();
        let handling = handle(&facts, &mut steps, &mut sources, event);
        if let Some(result) = timing.run(&None, handling).await.transpose() {
            return Ok(LastEvent { result, timing });
        }
        agents.slow_record.record(timing).await;
    }
}

/// What runs a decision's steps.
struct Steps<'s, 'a> {
    agents: &'a Agents,
    daemon: &'a dyn Daemon,
    controls: &'a Controls,
    wants_reports: &'a watch::Sender<bool>,
    hold: &'s mut Option<OwnedRwLockReadGuard<()>>,
    restore: Restore<'a>,
    execution: &'s mut Connected,
}

async fn handle<'a>(
    facts: &decide::Execution,
    actions: &mut Steps<'_, 'a>,
    sources: &mut Sources<'a>,
    event: Event,
) -> Result<Option<Ended>> {
    let execution = &mut *actions.execution;
    let ids = (&execution.id, &execution.space.id);
    let mut records = records_for(actions.agents, actions.controls, ids, &event).await;
    if matches!(event, Event::StopAsked)
        && duplicate_disk_stop(&execution.connection.phase, &records)
    {
        return Ok(None);
    }
    if matches!(
        event,
        Event::StopAsked | Event::Paused(_) | Event::AgentSaved(_)
    ) && let Some(protection) = sources.disk.borrow().clone()
    {
        apply_disk_stop(&mut records, protection);
    }
    let connection = std::mem::replace(&mut execution.connection, Connection::registered());
    let Decision {
        connection,
        steps,
        task,
        wake,
        end,
    } = decide::decide(facts, connection, &records, event);
    execution.connection = connection;
    let (numbering, steps) = execution.numbering.tell(records.space_number, steps);
    execution.numbering = numbering;
    sources.schedule(actions.restore, task, wake);
    for step in steps {
        if let Some(result) = actions.run(step).await? {
            sources.pending.push_back(result);
        }
    }
    match end {
        None => Ok(None),
        Some(End::Finished { exit, stopped }) => Ok(Some(Ended::Finished { exit, stopped })),
        Some(End::Detached) => Ok(Some(Ended::Detached)),
        Some(End::Failed(error)) => anyhow::bail!(error),
    }
}

fn duplicate_disk_stop(phase: &decide::Phase, records: &Records) -> bool {
    use shoal_protocol::agent_ends::EndCause;
    let decide::Phase::Waiting(decide::Wait::Recovery(recovery)) = phase else {
        return false;
    };
    !records.shutting_down
        && matches!(recovery.protection.cause, EndCause::DiskSpace { .. })
        && records
            .protection()
            .is_some_and(|stop| matches!(stop.cause, EndCause::DiskSpace { .. }))
}

/// Have `records` hold the disk stop `protection` that the relay sends
/// agents before protection records it, as a full disk may refuse that
/// record.
pub(super) fn apply_disk_stop(records: &mut Records, protection: crate::model::Protection) {
    if records.stop_request().is_some() || records.restarting() {
        return;
    }
    if records.tracked.is_some() {
        records.protection.get_or_insert(protection);
    } else {
        use shoal_daemon_base::stops::{Save, StopRequest};
        records.stop = Some(StopRequest::requested(protection.cause, Save::Everything));
    }
}

struct Sources<'a> {
    disk: watch::Receiver<Option<crate::model::Protection>>,
    incoming: &'a mut mpsc::Receiver<Result<ExecutionEvent>>,
    agents: &'a Agents,
    pending: VecDeque<Event>,
    task: Pending<'a, Event>,
    wake: Pending<'a, ()>,
}

impl<'a> Sources<'a> {
    fn schedule(
        &mut self,
        restore: Restore<'a>,
        task: Slot<Task>,
        wake: Slot<std::time::Duration>,
    ) {
        match task {
            Slot::Keep => {}
            Slot::Set(next) => self.task = Some(started_task(restore, next)),
            Slot::Clear => self.task = None,
        }
        match wake {
            Slot::Keep => {}
            Slot::Set(after) => self.wake = Some(Box::pin(tokio::time::sleep(after))),
            Slot::Clear => self.wake = None,
        }
    }

    async fn next(&mut self, execution: &mut Connected) -> Result<Event> {
        if let Some(event) = self.pending.pop_front() {
            return Ok(event);
        }
        let listen = execution.connection.phase.listens();
        let stop = &mut execution.stop;
        let grants = &mut execution.job_grants;
        loop {
            tokio::select! {
                biased;
                changed = self.disk.changed(), if matches!(execution.connection.phase, decide::Phase::Running { .. }) => {
                    changed?;
                    if self.disk.borrow_and_update().is_some() {
                        return Ok(Event::StopAsked);
                    }
                }
                event = self.incoming.recv(), if listen.wrapper => {
                    return Ok(match event {
                        Some(Ok(event)) => event.into(),
                        Some(Err(error)) => Event::Disconnected { error: format!("{error:#}") },
                        None => Event::Disconnected { error: "execution disconnected".into() },
                    });
                }
                changed = stop.changed(), if listen.stops => {
                    changed?;
                    if *stop.borrow_and_update() {
                        return Ok(Event::StopAsked);
                    }
                }
                () = execution_recovery::recovery_disabled(self.agents), if listen.recovery_policy => {
                    return Ok(Event::RecoveryDisabled);
                }
                Some(tokens) = super::job_tokens::next_grant(grants) => {
                    return Ok(Event::Granted { tokens });
                }
                () = pending(&mut self.wake) => {
                    self.wake = None;
                    return Ok(Event::WakeDue);
                }
                event = pending(&mut self.task) => {
                    self.task = None;
                    return Ok(event);
                }
            }
        }
    }
}

/// What `slot` waits on, or nothing.
async fn pending<T>(slot: &mut Pending<'_, T>) -> T {
    match slot {
        Some(future) => future.await,
        None => std::future::pending().await,
    }
}

/// The future of `task`.
fn started_task<'a>(
    restore: Restore<'a>,
    task: Task,
) -> Pin<Box<dyn Future<Output = Event> + Send + 'a>> {
    match task {
        Task::Sleep(duration) => Box::pin(async move {
            tokio::time::sleep(duration).await;
            Event::Elapsed
        }),
        Task::Admit => Box::pin(restore.admit()),
    }
}

/// The records of execution `id` of the space `space` as `event` arrives.
/// A wrapper that reported its child waits for the start's acknowledgement
/// under a time limit, so the read for that start sends it keepalives, as
/// recording the start does.
async fn records_for(
    agents: &Agents,
    controls: &Controls,
    (id, space): (&ExecutionId, &SpaceId),
    event: &Event,
) -> Records {
    let reading = read_records(agents, id, space);
    match event {
        Event::Started(_) => keeping_alive(reading, controls).await.0,
        _ => reading.await,
    }
}

async fn read_records(agents: &Agents, id: &ExecutionId, space: &SpaceId) -> Records {
    let tracked = (agents.executions)
        .with_agent(id, |agent| agent.unrecorded_stop.clone())
        .await;
    let recorded = super::records::recorded(&agents.store.state(), id, space);
    let recorded = recorded.unwrap_or_else(|error| {
        crate::log!("records of execution {id} unreadable: {error:#}");
        Records::default()
    });
    Records {
        tracked,
        shutting_down: agents.executions.shutting_down(),
        recovery_enabled: agents.config.current().machine.overload.recovery.enabled,
        ..recorded
    }
}

fn name(event: &Event) -> &'static str {
    match event {
        Event::Started(_) => "started",
        Event::Paused(_) => "paused",
        Event::Finished { .. } => "finished",
        Event::ChildExited => "child_exited",
        Event::Register { .. } => "register",
        Event::Wake => "wake",
        Event::CommandStopped { .. } => "command_stopped",
        Event::WaitEnded { .. } => "wait_ended",
        Event::Disconnected { .. } => "disconnected",
        Event::Tokens(_) => "tokens",
        Event::Granted { .. } => "granted",
        Event::StopAsked => "stop_asked",
        Event::RecoveryDisabled => "recovery_disabled",
        Event::ReattachedWaiting(_) => "reattached_waiting",
        Event::Acknowledged(_) => "acknowledged",
        Event::ChildReleased(_) => "child_released",
        Event::Reregistered(_) => "reregistered",
        Event::CommandKept(_) => "command_kept",
        Event::RestoreLeft(_) => "restore_left",
        Event::AgentSaved(_) => "agent_saved",
        Event::Proven(_) => "proven",
        Event::DoneChecked(_) => "done_checked",
        Event::Queued(_) => "queued",
        Event::Elapsed => "elapsed",
        Event::Admitted(_) => "admitted",
        Event::Settled(_) => "settled",
        Event::Resumed(_) => "resumed",
        Event::HandedOver(_) => "handed_over",
        Event::Woken { .. } => "woken",
        Event::WakeDue => "wake_due",
    }
}

#[cfg(test)]
mod tests;
