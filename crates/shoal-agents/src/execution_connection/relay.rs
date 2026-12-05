//! The connection's loop: it reads each event, has
//! [`decide`](crate::executions::decide::decide) decide it over what the
//! execution's records hold, and runs the steps the decision returns,
//! whose results arrive as the next events.
use std::collections::{BTreeMap, VecDeque};
use std::future::Future;
use std::pin::Pin;

use anyhow::Result;
use shoal_core::ai::SkillDirectory;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use tokio::sync::{OwnedRwLockReadGuard, mpsc, watch};

use super::keepalive::keeping_alive;
use super::{Connected, Controls, Ended, RecordedPause, record_pause, register_again, start};
use crate::Agents;
use crate::daemon::Daemon;
use crate::execution_recovery::{self, Restore, Resumes};
use crate::executions::decide::{
    self, Connection, Decision, End, Event, Hold, Records, Slot, StartedChild, Step, Task,
};
use crate::places::ExecutionPlace;
use crate::protocol::{Control, ExecutionEvent};
use crate::saved_agents::pauses::Halt;
use crate::saved_agents::saving::PausedAgent;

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

/// Decide each event of `execution` and run its steps until the wrapper
/// reports its exit or detaches for a daemon shutdown.
pub(super) async fn relay(relay: Relay<'_>, execution: &mut Connected) -> Result<Ended> {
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
    let mut pending = VecDeque::new();
    if std::mem::take(&mut execution.continues_wait) {
        pending.push_back(Event::ReattachedWaiting);
    }
    let (id, space) = (execution.id.clone(), execution.space.id.clone());
    let restore = Restore {
        agents,
        daemon,
        execution_id: &id,
        workspace_id: &space,
    };
    let mut task: Pending<'_, Event> = None;
    let mut wake: Pending<'_, ()> = None;
    loop {
        let event = match pending.pop_front() {
            Some(event) => event,
            None => {
                let listen = execution.connection.phase.listens();
                let mut sources = Sources {
                    incoming: &mut *incoming,
                    stop: &mut execution.stop,
                    agents,
                    task: &mut task,
                    wake: &mut wake,
                };
                sources.next(listen).await?
            }
        };
        let records = records_for(agents, controls, (&id, &space), &event).await;
        let connection = std::mem::replace(&mut execution.connection, Connection::registered());
        let Decision {
            connection,
            steps,
            task: next_task,
            wake: next_wake,
            end,
        } = decide::decide(&facts, connection, &records, event);
        execution.connection = connection;
        let (numbering, steps) = execution.numbering.tell(records.space_number, steps);
        execution.numbering = numbering;
        match next_task {
            Slot::Keep => {}
            Slot::Set(next) => task = Some(started_task(restore, next)),
            Slot::Clear => task = None,
        }
        match next_wake {
            Slot::Keep => {}
            Slot::Set(after) => wake = Some(Box::pin(tokio::time::sleep(after))),
            Slot::Clear => wake = None,
        }
        let mut steps_of = Steps {
            agents,
            daemon,
            controls,
            wants_reports,
            hold: &mut *hold,
            restore,
            execution: &mut *execution,
        };
        for step in steps {
            if let Some(result) = steps_of.run(step).await? {
                pending.push_back(result);
            }
        }
        match end {
            None => {}
            Some(End::Finished { exit, stopped }) => return Ok(Ended::Finished { exit, stopped }),
            Some(End::Detached) => return Ok(Ended::Detached),
            Some(End::Failed(error)) => anyhow::bail!(error),
        }
    }
}

/// What the loop waits on for its next event.
struct Sources<'s, 'a> {
    incoming: &'s mut mpsc::Receiver<Result<ExecutionEvent>>,
    stop: &'s mut watch::Receiver<bool>,
    agents: &'a Agents,
    task: &'s mut Pending<'a, Event>,
    wake: &'s mut Pending<'a, ()>,
}

impl Sources<'_, '_> {
    /// The next event of what `listen` names, or of what the decisions
    /// wait on. The wrapper's events come first.
    async fn next(&mut self, listen: decide::Listen) -> Result<Event> {
        loop {
            tokio::select! {
                biased;
                event = self.incoming.recv(), if listen.wrapper => {
                    return Ok(match event {
                        Some(Ok(event)) => event.into(),
                        Some(Err(error)) => Event::Disconnected { error: format!("{error:#}") },
                        None => Event::Disconnected { error: "execution disconnected".into() },
                    });
                }
                changed = self.stop.changed(), if listen.stops => {
                    changed?;
                    if *self.stop.borrow_and_update() {
                        return Ok(Event::StopAsked);
                    }
                }
                () = execution_recovery::recovery_disabled(self.agents), if listen.recovery_policy => {
                    return Ok(Event::RecoveryDisabled);
                }
                () = pending(self.wake) => {
                    *self.wake = None;
                    return Ok(Event::WakeDue);
                }
                event = pending(self.task) => {
                    *self.task = None;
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

/// What the store and the daemon hold of execution `id` of the space
/// `space`, read in one transaction. One the store cannot read reads as
/// nothing recorded.
async fn read_records(agents: &Agents, id: &ExecutionId, space: &SpaceId) -> Records {
    let tracked = (agents.executions)
        .with_agent(id, |agent| agent.unrecorded_stop.clone())
        .await;
    let (execution, space) = (id.clone(), space.clone());
    let recorded = (agents.store)
        .read(move |db| {
            use crate::saved_agents::rows;
            let saved = rows::of_execution(db, &execution)?;
            Ok(Records {
                stop: crate::executions::stop_requests::get(db, &execution)?,
                protection: crate::control::stops::get(db, &execution)?,
                restart: (crate::restarts::record::under_way(db, &execution)?)
                    .map(|under_way| under_way.state),
                saved_stopped: saved.is_some_and(|(_, entry)| {
                    matches!(
                        entry.value,
                        crate::execution::recovery::SavedValue::Stopped(_)
                    )
                }),
                space_number: shoal_store::spaces::number(db, &space)?,
                ..Records::default()
            })
        })
        .await;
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

impl Steps<'_, '_> {
    /// Run `step`, returning the result it reports.
    async fn run(&mut self, step: Step) -> Result<Option<Event>> {
        let (agents, daemon, restore) = (self.agents, self.daemon, self.restore);
        let id = restore.execution_id;
        Ok(match step {
            Step::Send(control) => {
                self.controls.send(&control).await?;
                None
            }
            Step::Tell(control) => {
                // A lost connection ends the wait through the wrapper's
                // events.
                let _ = self.controls.send(&control).await;
                None
            }
            Step::Resume(resumed) => {
                self.resume(resumed).await?;
                None
            }
            Step::ReportStatus => {
                self.wants_reports.send_replace(true);
                None
            }
            Step::Hold(change) => {
                self.change_hold(change).await;
                None
            }
            Step::AcknowledgeStart {
                child,
                resumed_here,
                restored_record,
            } => Some(self.acknowledge(child, resumed_here, restored_record).await),
            Step::ReleaseChild => {
                let released = agents.release_exited_child(daemon, id, restore.workspace_id);
                Some(Event::ChildReleased(released.await.map_err(text)))
            }
            Step::RegisterAgain { origin } => Some(self.register_again(origin).await),
            Step::KeepCommand { argv, report } => Some(self.keep_command(argv, report).await),
            Step::LeaveRestoreToQueue { environment } => {
                let left = agents.leave_restore_to_queue(id, &environment).await;
                Some(Event::RestoreLeft(left))
            }
            Step::RecordPause {
                memory,
                ended,
                cause,
            } => {
                let pause = RecordedPause {
                    reported: memory,
                    ended,
                    sent: cause,
                };
                self.record_pause(pause).await;
                None
            }
            Step::SaveAgent { halt, environment } => {
                Some(self.save_agent(&halt, environment).await)
            }
            Step::StopSurvivors => {
                execution_recovery::stop_survivors(restore).await;
                None
            }
            Step::Prove { patience } => Some(restore.prove(patience).await),
            Step::NotifyRestoreWaits { issue } => {
                restore.notify_waits(&issue).await;
                None
            }
            Step::RestartWaits { issue } => {
                agents.restart_waits(id, &issue).await;
                None
            }
            Step::Checkpoint => {
                restore.checkpoint().await;
                None
            }
            Step::DoneCancels { protection } => Some(restore.done_cancels(&protection).await),
            Step::QueueRestore => Some(restore.queue().await),
            Step::Settle => Some(restore.settle().await),
            Step::ResumeRestarted { change } => Some(self.resumes().restarted(change).await),
            Step::ResumeAdmitted { grant } => Some(self.resumes().admitted(grant).await),
            Step::HandOver { change } => Some(restore.hand_over(change).await),
            Step::FailRestart { reason } => {
                agents.fail_restart(id, reason).await;
                None
            }
            Step::RecordInteraction => {
                agents.record_agent_interaction(id).await;
                None
            }
            Step::WakeRestore => Some(restore.wake().await),
            Step::Log(message) => {
                crate::log!("{message}");
                None
            }
        })
    }

    /// Keep the command `argv` a pause stopped for `shoal resume`.
    async fn keep_command(
        &self,
        argv: Vec<String>,
        report: shoal_ids::report_ids::ReportId,
    ) -> Event {
        let (space, id) = (self.restore.workspace_id, self.restore.execution_id);
        let kept = self.agents.save_stopped_command(space, id, (argv, report));
        let kept = kept.await.map_err(|error| {
            crate::log!("stopped command of {id} not kept: {error:#}");
            text(error)
        });
        Event::CommandKept(kept)
    }

    /// Record that the agent stopped as its wrapper's `pause` reports.
    async fn record_pause(&self, pause: RecordedPause) {
        let (space, id) = (self.restore.workspace_id, self.restore.execution_id);
        if let Some(tracked) = &self.execution.agent {
            record_pause(self.agents, space, id, tracked, pause).await;
        }
    }

    /// Save the paused agent for what `halt` paused it for.
    async fn save_agent(&self, halt: &Halt, environment: BTreeMap<String, String>) -> Event {
        let Some(tracked) = &self.execution.agent else {
            return Event::AgentSaved(Err("the execution runs no agent to save".into()));
        };
        let paused = PausedAgent {
            space: self.restore.workspace_id,
            execution: self.restore.execution_id,
            agent: tracked,
            halt,
            restores: self.execution.recover,
            environment,
        };
        Event::AgentSaved(self.agents.save_paused_agent(paused).await.map_err(text))
    }

    /// What resumes the waiting agent in this wrapper.
    fn resumes(&self) -> Resumes<'_> {
        Resumes {
            restore: self.restore,
            runs_under: self.execution.agent.as_ref().map(|agent| agent.narrowing),
            takes_narrowing: self.execution.takes_narrowing,
            skills: self.execution.skills.as_ref(),
        }
    }

    /// Resume the waiting agent as `resumed` says, which then runs under
    /// the narrowing it gives.
    async fn resume(&mut self, resumed: decide::Resumed) -> Result<()> {
        let decide::Resumed {
            ports,
            narrowing,
            saved,
        } = resumed;
        if let (Some(tracked), Some(narrowing)) = (self.execution.agent.as_mut(), narrowing) {
            tracked.narrowing = narrowing;
        }
        let executable = crate::installed::started().identity();
        let resume = Control::Resume {
            ports,
            executable,
            narrowing,
            saved,
        };
        self.controls.send(&resume).await
    }

    async fn change_hold(&mut self, change: Hold) {
        let gates = &self.agents.gates;
        match change {
            Hold::Take if self.hold.is_none() => *self.hold = Some(gates.owned_operation().await),
            Hold::TryTake if self.hold.is_none() => *self.hold = gates.try_owned_operation(),
            Hold::Release => *self.hold = None,
            Hold::Take | Hold::TryTake => {}
        }
    }

    /// Record the start of `child` and acknowledge it, with the update hold.
    async fn acknowledge(
        &mut self,
        child: StartedChild,
        resumed_here: bool,
        restored_record: bool,
    ) -> Event {
        let execution = &mut *self.execution;
        let starting = start::Starting {
            execution_id: &execution.id,
            space: &execution.space,
            agent: (execution.agent.as_ref()).map(|tracked| start::StartingAgent {
                tracked,
                resumed_here,
                unqueued: execution.unqueued,
                source: execution.source.take(),
            }),
            restored_record,
            restores_unclaimed: execution.restores_unclaimed,
            update_hold: self.hold.take(),
        };
        let acknowledged =
            start::acknowledge(self.agents, self.daemon, self.controls, starting, child);
        Event::Acknowledged(acknowledged.await.map_err(text))
    }

    /// Plan the wrapper's registration again from `origin`, keeping the
    /// skill directory its agent's tool reads under the new plan.
    async fn register_again(&mut self, origin: Option<Box<shoal_core::sessions::Origin>>) -> Event {
        let execution = &mut *self.execution;
        let place = origin.map(|origin| ExecutionPlace {
            origin: *origin,
            agent: execution.agent.is_some(),
        });
        let (id, space, tier) = (&execution.id, &execution.space.id, execution.tier);
        let (plan, skills): (_, Option<SkillDirectory>) =
            register_again(self.agents, self.daemon, id, space, tier, place).await;
        execution.skills = skills;
        Event::Reregistered(plan)
    }
}

/// The text a decision reads of `error`.
fn text(error: anyhow::Error) -> String {
    format!("{error:#}")
}
