//! Long-lived execution connections: the daemon side of the wrapper protocol.
//! Once [`registration`] registers the execution, the wrapper reports its
//! child and completion; the daemon relays stop and recovery controls and
//! records the outcome.
use crate::control::ProtectionExt;
use shoal_daemon_base::slow_record::Unit;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::agent_ends::{EndCause, SessionEnd};
use shoal_protocol::executions::{Tier, TrackedAgent};
use shoal_protocol::launches::LaunchSource;
use shoal_protocol::slow_units::UnitKind;
use std::sync::Arc;

use shoal_core::ai::SkillDirectory;

use anyhow::{Context, Result, ensure};
use tokio::{
    net::UnixStream,
    sync::{OwnedRwLockReadGuard, mpsc, watch},
    task::JoinSet,
};

use crate::Agents;
use crate::daemon::Daemon;
use crate::execution::recovery::SavedValue;
use crate::execution_recovery;
use crate::executions::ExecutionKind;
use crate::executions::ReattachedExecution;
use crate::executions::StopRequest;
use crate::executions::lifecycle::decide::{self, AskedStop};
use crate::model::Protection;
use crate::model::Space;
use crate::places::ExecutionPlace;
use crate::process::identity::Identity;
use crate::program_status::Reports;
use crate::protocol;
use crate::protocol::Body;
use crate::protocol::Control;
use crate::protocol::Encoding;
use crate::protocol::Envelope;
use crate::protocol::ErrorCode;
use crate::protocol::ExecutionEvent;
use crate::protocol::Reattach;
use crate::protocol::Response;
use crate::protocol::ScopeMemory;
use crate::saved_agents::pauses::Halt;
use crate::saved_agents::saving::PausedAgent;
use crate::state::ExecutionState;
use keepalive::keeping_alive;
use registration::Registered;
use shoal_daemon_base::callers::Caller;
use shoal_daemon_base::events::AgentEvent;
use shoal_daemon_base::events::EventKind;
use shoal_protocol::executions::Restorer;
use shoal_protocol::space_names::SpaceSelector;

pub struct ExecutionContext {
    pub space: SpaceSelector,
    pub wrapper: Identity,
    pub kind: ExecutionKind,
    pub agent: Option<TrackedAgent>,
    pub recover: bool,
    pub reattach: bool,
    /// It runs a CI job the daemon's runner claimed.
    pub job: bool,
    /// It pushes for the workspace, as Shoal's own Git operation.
    pub publish: bool,
    /// The starting queue entry whose slot this agent takes over.
    pub queue_entry: Option<shoal_ids::queue_entry_ids::QueueEntryId>,
    /// The demo the command runs.
    pub demo: Option<shoal_protocol::demos::Launch>,
    /// Where the wrapper runs in a terminal host.
    pub origin: Option<shoal_core::sessions::Origin>,
    /// How a merge runs.
    pub merge: Option<crate::model::MergeOptions>,
    /// The caller starting the execution.
    pub caller: Caller,
}

/// An execution whose wrapper holds this connection.
pub struct Connected {
    id: ExecutionId,
    kind: ExecutionKind,
    /// The tier its command runs in, which a plan it registers again for
    /// keeps.
    tier: Tier,
    space: Space,
    agent: Option<TrackedAgent>,
    recover: bool,
    /// The wrapper keeps its command running when the daemon shuts down.
    reattach: bool,
    /// The wrapper has reported its running child.
    started: bool,
    /// The wrapper reattached while waiting to restore its stopped agent.
    awaiting_restore: bool,
    /// The daemon resumed the stopped agent, whose restored child has not
    /// started.
    resuming: bool,
    /// The wrapper took over no agent queue entry, so `shoal resume` started
    /// it rather than the daemon, and the agent it restores works on the
    /// assignment again.
    unqueued: bool,
    /// The wrapper reads [`Control::RestoreWaits`].
    hears_restore_waits: bool,
    /// The wrapper restores its agent under the narrowing a
    /// [`Control::Resume`] gives.
    takes_narrowing: bool,
    /// The wrapper's terminal reads the space's status reports.
    reports_status: bool,
    /// Its caller may restore the space's stopped agents, so its start takes
    /// what it restores that no claim holds, as once a daemon restart
    /// released its resume's claim.
    restores_unclaimed: bool,
    /// The daemon stopped the command before it finished.
    stopped: bool,
    /// What the stop the daemon sent names as its cause.
    stop_cause: Option<EndCause>,
    /// The stop last asked of the wrapper. The wrapper's exit is that
    /// stop's only once the wrapper saved its agent for it.
    stop_asked: AskedStop,
    /// The previous daemon asked the reattached wrapper to stop, so the
    /// wrapper may have saved its agent for it before this connection.
    stop_resumed: bool,
    /// Why Shoal cancelled on its own the automatic restore the wrapper
    /// waited for, which the agent's exit alert reports.
    restore_cancelled: Option<EndCause>,
    stop: watch::Receiver<bool>,
    /// What the execution changes in the merge records once it ends.
    records: Option<RecordChange>,
    /// What made the launch whose queue entry the agent took over, which
    /// its start records.
    source: Option<LaunchSource>,
    /// What the command's scope recorded of its memory, as the wrapper
    /// reported it.
    memory: ReportedMemory,
    /// The skill directory the agent's tool read under this daemon's latest
    /// plan, which a resume starts it with again; none for a wrapper that
    /// reattached, whose plan an earlier daemon gave.
    skills: Option<SkillDirectory>,
}

/// What the scope of an execution's run recorded of its memory, as the
/// wrapper reports it: a pause reports the run it stopped, a run restored
/// after it reports its own, and the end reports the last run's.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct ReportedMemory(Option<ScopeMemory>);

impl ReportedMemory {
    /// The run a pause stopped recorded `reported`.
    fn paused(&mut self, reported: Option<ScopeMemory>) {
        self.0 = reported;
    }

    /// A run started, which reports its own, so a paused run's goes with
    /// its pause.
    fn started(&mut self) {
        self.0 = None;
    }

    /// The command finished, reporting `reported` for its last run, or
    /// nothing after its pause reported it.
    fn finished(&mut self, reported: Option<ScopeMemory>) {
        self.0 = reported.or(self.0);
    }

    /// What the last run recorded, for the execution's end.
    fn last(self) -> Option<ScopeMemory> {
        self.0
    }
}

/// The end of an execution its wrapper reported: the exit code, and the
/// wrapper's own failure when that ended it.
pub struct Exit {
    pub code: i32,
    pub error: Option<String>,
}

/// How the wrapper's connection ended.
enum Ended {
    Finished(Exit),
    /// The daemon is shutting down and the wrapper will reattach.
    Detached,
}

/// Register the wrapper's execution, then serve it until completion.
pub async fn execute(
    mut stream: UnixStream,
    request_id: u64,
    agents: Arc<Agents>,
    daemon: Arc<dyn Daemon>,
    context: ExecutionContext,
    operation: OwnedRwLockReadGuard<()>,
) -> Result<()> {
    let unit =
        Unit::new(UnitKind::Request, "execute").acting_for(context.space.given_id().cloned());
    let registration = registration::register(&agents, &*daemon, context);
    let replying = keepalive::Replying {
        stream: &mut stream,
        request_id,
    };
    let registering = keeping_alive(registration, replying);
    let (registered, listening) = agents.slow_record.timed(unit, &None, registering).await;
    let Registered {
        execution,
        plan,
        git_guard: _git_guard,
    } = match registered {
        Ok(registered) => registered,
        Err(refusal) => {
            return protocol::write(&mut stream, &Response::new(request_id, *refusal)).await;
        }
    };
    let response = Response::new(request_id, Body::Execution(plan));
    let delivered = listening && protocol::write(&mut stream, &response).await.is_ok();
    if !delivered && registration::cancels_undelivered(&execution) {
        return registration::cancel(&agents, execution).await;
    }
    let encoding = Encoding::MessagePack;
    serve(
        stream, encoding, &agents, &*daemon, execution, None, operation,
    )
    .await
}

/// Restore a wrapper's connection after a daemon restart, then serve it like
/// any other, in the `encoding` it chose, sending it only the controls the
/// protocol its request's `envelope` names reads. A refusal tells the wrapper
/// to stop its command.
pub async fn reattach(
    mut stream: UnixStream,
    encoding: Encoding,
    envelope: Envelope,
    agents: Arc<Agents>,
    daemon: Arc<dyn Daemon>,
    request: Reattach,
    operation: OwnedRwLockReadGuard<()>,
) -> Result<()> {
    let reattached = async {
        // Where the platform reports it, the peer must be the recorded wrapper.
        let peer = stream.peer_cred()?.pid();
        ensure!(
            peer.is_none_or(|pid| u32::try_from(pid).ok() == Some(request.wrapper.pid)),
            "only the execution's wrapper can reattach it"
        );
        agents.reattach_execution(&*daemon, &request).await
    }
    .await;
    let ReattachedExecution {
        space,
        stop,
        stopping,
    } = match reattached {
        Ok(reattached) => reattached,
        Err(error) => {
            let body = Body::error(ErrorCode::ExecutionFailed, format!("{error:#}"));
            let refusal = Response::new(envelope.id, body);
            return encoding.write(&mut stream, &refusal).await;
        }
    };
    // Only an agent's wrapper registers again, and no push runs one.
    let tier = crate::executions::tier::Runs {
        kind: ExecutionKind::Command,
        agent: request.agent.is_some(),
        publish: false,
    }
    .tier();
    let request_agent = request.agent.is_some();
    let execution = Connected {
        id: request.execution,
        kind: ExecutionKind::Command,
        tier,
        space,
        agent: request.agent.map(|name| TrackedAgent {
            name,
            model: request.model,
            mode: (request.mode).unwrap_or(crate::config::modes::ModeName::DEFAULT),
            narrowing: request.narrowing,
            new_session: false,
        }),
        recover: request.recover,
        reattach: true,
        started: true,
        awaiting_restore: request.awaiting_restore.is_some(),
        resuming: false,
        // Its agent started before the daemon restarted.
        unqueued: false,
        hears_restore_waits: envelope.protocol >= protocol::RESTORE_WAITS,
        takes_narrowing: envelope.protocol >= protocol::RESUME_NARROWING,
        reports_status: request.reports_status,
        // Its start was recorded before the daemon restarted.
        restores_unclaimed: false,
        stopped: false,
        // A wrapper that reports its exit at once still ends for the stop
        // the previous daemon asked.
        stop_asked: (stopping.as_ref()).map_or(AskedStop::None, |request| {
            AskedStop::of(request.saves(request_agent))
        }),
        stop_resumed: stopping.is_some(),
        stop_cause: stopping.map(|request| request.cause),
        restore_cancelled: None,
        stop,
        records: None,
        source: None,
        memory: ReportedMemory::default(),
        skills: None,
    };
    serve(
        stream,
        encoding,
        &agents,
        &*daemon,
        execution,
        Some(Response::new(envelope.id, Body::Ok)),
        operation,
    )
    .await
}

/// Relay controls and events after `response`, unless the caller already sent
/// it, until the wrapper reports completion or disconnects, then record the
/// outcome. A wrapper reattaches only while its child runs with the daemon's
/// acknowledgement or while it waits to restore its agent. So the
/// registration's `operation` holds back a daemon update until the child runs,
/// and an overload stop or a reattachment while waiting holds it back until the
/// agent is restored. A running execution holds back no update; recording its
/// changes takes the guard again.
async fn serve(
    stream: UnixStream,
    encoding: Encoding,
    agents: &Agents,
    daemon: &dyn Daemon,
    mut execution: Connected,
    response: Option<Response>,
    operation: OwnedRwLockReadGuard<()>,
) -> Result<()> {
    let (reader, mut writer) = stream.into_split();
    let (events, mut incoming) = mpsc::channel(4);
    let mut readers = JoinSet::new();
    readers.spawn(read_execution_events(reader, encoding, events));
    let mut handoff_claimed = false;
    let mut unattachable = (!execution.started || execution.awaiting_restore).then_some(operation);
    let responded = match &response {
        Some(response) => encoding.write(&mut writer, response).await,
        None => Ok(()),
    };
    let controls = Controls::new(writer, encoding);
    let result = match responded {
        Ok(()) => {
            relay_reporting(
                agents,
                daemon,
                &mut execution,
                &controls,
                &mut incoming,
                &mut handoff_claimed,
                &mut unattachable,
            )
            .await
        }
        Err(error) => Err(error),
    };
    readers.abort_all();
    // The Git gate the registration holds keeps the default branch as the
    // execution left it until the records and the lookup of a pushed merge's
    // runs follow it.
    if let Some(change) = &execution.records
        && !matches!(result, Ok(Ended::Detached))
    {
        daemon.merges().update_merge_records(change).await;
        daemon.merges().follow_pushed_merge_runs(change).await;
    }
    let result = match result {
        Ok(Ended::Detached) => {
            agents.detach_execution(&execution.id).await;
            return Ok(());
        }
        Ok(Ended::Finished(exit)) => {
            (agents.record_completion_step(&execution.id, ExecutionState::Finished)).await;
            Ok(exit)
        }
        Err(error) => Err(error),
    };
    // A restore ends when its wrapper finishes. One that lost its connection
    // keeps its place: its wrapper reattaches, or once its execution ends
    // the daemon starts its agent elsewhere.
    if execution.agent.is_some() && result.is_ok() {
        agents.remove_restore(&execution.id).await;
    }
    let operation = match unattachable {
        Some(operation) => operation,
        None => match agents.gates.try_owned_operation() {
            Some(operation) => operation,
            // An update is restarting the daemon; the wrapper reports its
            // exit to the replacement.
            None if execution.reattach && result.is_ok() => {
                agents.detach_execution(&execution.id).await;
                return Ok(());
            }
            None => agents.gates.owned_operation().await,
        },
    };
    finish(
        agents,
        daemon,
        execution,
        controls,
        result,
        handoff_claimed,
        operation,
    )
    .await
}

/// Relay as [`relay`] does, with the space's status reports going out
/// beside it once the wrapper says its terminal reads them, until the relay
/// ends.
async fn relay_reporting(
    agents: &Agents,
    daemon: &dyn Daemon,
    execution: &mut Connected,
    controls: &Controls,
    incoming: &mut mpsc::Receiver<Result<ExecutionEvent>>,
    handoff_claimed: &mut bool,
    unattachable: &mut Option<OwnedRwLockReadGuard<()>>,
) -> Result<Ended> {
    let (wants_reports, wanted) = watch::channel(execution.reports_status);
    let (ending, ended) = watch::channel(false);
    let reports = Reports {
        space: execution.space.clone(),
        execution: execution.id.clone(),
        agent: execution.agent.as_ref().map(|agent| agent.name.clone()),
    };
    let relayed = async {
        let result = relay(
            agents,
            daemon,
            execution,
            controls,
            &wants_reports,
            incoming,
            handoff_claimed,
            unattachable,
        )
        .await;
        // A report being sent goes out whole before the connection's end.
        ending.send_replace(true);
        result
    };
    let (result, ()) = tokio::join!(
        relayed,
        reports.run(agents, daemon, controls, wanted, ended)
    );
    result
}

/// Exchange controls and events until the wrapper reports its exit code or
/// detaches for a daemon shutdown.
#[expect(
    clippy::too_many_arguments,
    reason = "the connection's state, beside the service and the daemon"
)]
async fn relay(
    agents: &Agents,
    daemon: &dyn Daemon,
    execution: &mut Connected,
    controls: &Controls,
    wants_reports: &watch::Sender<bool>,
    incoming: &mut mpsc::Receiver<Result<ExecutionEvent>>,
    handoff_claimed: &mut bool,
    unattachable: &mut Option<OwnedRwLockReadGuard<()>>,
) -> Result<Ended> {
    let Connected {
        id: execution_id,
        kind,
        tier,
        space,
        agent,
        recover,
        reattach,
        started,
        awaiting_restore,
        resuming,
        unqueued,
        hears_restore_waits,
        takes_narrowing,
        restores_unclaimed,
        stopped,
        stop_cause,
        stop_asked,
        stop_resumed,
        restore_cancelled,
        stop,
        source,
        memory,
        skills,
        ..
    } = execution;
    let reattach = *reattach;
    let stopping = Stopping {
        execution_id,
        kind: *kind,
        agent: agent.is_some(),
        recover: *recover,
        reattach,
    };
    let mut awaiting_started = !*started;
    // A wrapper that reattached while waiting continues its pause here,
    // whose agent the daemon saved before.
    let mut resumed_pause = std::mem::take(awaiting_restore);
    let mut saved_before = false;
    let mut sent_stop = resumed_pause;
    // The wrapper saved its agent as stopped on this connection.
    let mut saved_here = false;
    let mut recovering = resumed_pause;
    // What the stop the daemon sent saves of the agent it pauses.
    let mut sent_halt = None;
    // The daemon claimed the record a resumed agent restores from, which
    // keeps permission changes out until it starts.
    let mut restored_record = false;
    loop {
        let event = if std::mem::take(&mut resumed_pause) {
            saved_before = true;
            ExecutionEvent::Paused {
                memory: None,
                ended: None,
                environment: Default::default(),
            }
        } else if awaiting_started {
            incoming.recv().await.context("execution disconnected")??
        } else {
            let event = incoming.recv();
            tokio::pin!(event);
            loop {
                tokio::select! {
                    event = &mut event => break event.context("execution disconnected")??,
                    changed = stop.changed(), if !sent_stop => {
                        changed?;
                        if *stop.borrow_and_update() {
                            let PreparedStop { control, recovery, cause } = prepare_stop(agents,stopping).await;
                            *stop_cause = cause;
                            if let Some(recovery) = recovery {
                                recovering = recovery.recovering;
                                // An update waits for the restore.
                                if recovering && unattachable.is_none() {
                                    *unattachable = agents.gates.try_owned_operation();
                                }
                            }
                            sent_halt = Halt::sent(&control);
                            controls.send(&control).await?;
                            if matches!(control, Control::Detach) {
                                return Ok(Ended::Detached);
                            }
                            sent_stop = true;
                            *stop_asked = AskedStop::of(sent_halt.is_some());
                        }
                    }
                }
            }
        };
        match event {
            ExecutionEvent::Started {
                child,
                group_id,
                restored,
                restored_from,
                reports_status,
            } => {
                awaiting_started = false;
                if reports_status {
                    wants_reports.send_replace(true);
                }
                *started = true;
                memory.started();
                let starting = start::Starting {
                    execution_id,
                    space,
                    agent: agent.as_ref().map(|tracked| start::StartingAgent {
                        tracked,
                        resumed_here: std::mem::take(resuming),
                        unqueued: *unqueued,
                        source: source.take(),
                    }),
                    restored_record: std::mem::take(&mut restored_record),
                    restores_unclaimed: *restores_unclaimed,
                    update_hold: unattachable.take(),
                };
                let child = start::StartedChild {
                    child,
                    group_id,
                    restored,
                    restored_from,
                };
                start::acknowledge(agents, daemon, controls, starting, child).await?;
            }
            ExecutionEvent::Finished {
                exit_code,
                error,
                memory: reported,
            } => {
                let saved = saved_here
                    || (*stop_resumed
                        && *stop_asked == AskedStop::Saving
                        && saved_for_stop(agents, execution_id).await);
                *stopped = decide::ends_for_stop(*stop_asked, saved);
                memory.finished(reported);
                let exit = Exit {
                    code: exit_code,
                    error,
                };
                return Ok(Ended::Finished(exit));
            }
            ExecutionEvent::ChildExited => {
                // A daemon update waits from the release until the next run
                // registers, as it does for a start, so it cannot detach the
                // wrapper while that registration waits for its answer.
                let operation = match unattachable.take() {
                    Some(operation) => operation,
                    None => agents.gates.owned_operation().await,
                };
                // A refusal stops the demo instead of letting it run again.
                let control = match agents
                    .release_exited_child(daemon, execution_id, &space.id)
                    .await
                {
                    Ok(()) => Control::ChildReleased,
                    Err(error) => refusal(&error),
                };
                if let Some(cause) = refusal_cause(&control) {
                    sent_stop = true;
                    *stop_asked = AskedStop::NotSaving;
                    *stop_cause = Some(cause);
                }
                controls.send(&control).await?;
                *unattachable = Some(operation);
            }
            // A wake that crossed the restore it asks for, or reached a
            // wrapper no restore waits for, has nothing left to start.
            ExecutionEvent::Wake => {}
            ExecutionEvent::CommandStopped { argv, report } => {
                let kept = agents.save_stopped_command(&space.id, execution_id, (argv, report));
                let answer = match kept.await {
                    Ok(()) => Control::CommandKept,
                    Err(error) => {
                        crate::log!("stopped command of {execution_id} not kept: {error:#}");
                        let error = format!("{error:#}");
                        Control::CommandNotKept { error }
                    }
                };
                controls.send(&answer).await?;
            }
            // A wrapper whose session ended as the daemon resumed its agent
            // leaves the restore to the agent queue all the same.
            ExecutionEvent::WaitEnded { environment } => {
                let restorer = (agents.leave_restore_to_queue(execution_id, &environment)).await;
                controls.send(&Control::Saved { restorer }).await?;
            }
            ExecutionEvent::Register { origin } => {
                // As for a start, a daemon update waits until the next child
                // runs, since the wrapper cannot reattach before it does.
                let operation = match unattachable.take() {
                    Some(operation) => operation,
                    None => agents.gates.owned_operation().await,
                };
                let place = origin.map(|origin| ExecutionPlace {
                    origin: *origin,
                    agent: agent.is_some(),
                });
                let control = register_again(agents, daemon, execution_id, &space.id, *tier, place);
                let (control, registered) = control.await;
                *skills = registered;
                if let Some(cause) = refusal_cause(&control) {
                    sent_stop = true;
                    *stop_asked = AskedStop::NotSaving;
                    *stop_cause = Some(cause);
                }
                controls.send(&control).await?;
                *unattachable = Some(operation);
            }
            ExecutionEvent::Paused {
                memory: reported,
                ended,
                environment,
            } => {
                *handoff_claimed = true;
                // Named again by the stop's alert once the wrapper finishes
                // without a restore; a restored run reports its own.
                memory.paused(reported);
                if let Some(tracked) = agent {
                    let sent = stop_cause.clone();
                    let pause = Pause {
                        reported,
                        ended,
                        sent,
                    };
                    record_pause(agents, &space.id, execution_id, tracked, pause).await;
                    if !std::mem::take(&mut saved_before) {
                        let oom_kills = reported.map_or(0, |memory| memory.oom_kills);
                        let paused = PausedAgent {
                            space: &space.id,
                            execution: execution_id,
                            agent: tracked,
                            halt: &Halt::reported(sent_halt.as_ref(), ended, oom_kills),
                            restores: *recover,
                            environment,
                        };
                        let restorer = agents.save_paused_agent(paused).await?;
                        recovering = restorer == Restorer::Wrapper;
                        controls.send(&Control::Saved { restorer }).await?;
                    }
                }
                // A wrapper whose own session ended saves its agent unasked,
                // which stops the agent as a requested pause does.
                sent_stop = true;
                saved_here = true;
                if !recovering {
                    execution_recovery::stop_survivors(agents, daemon, execution_id, &space.id)
                        .await;
                    continue;
                }
                use execution_recovery::{Action, Resumed};
                // An update waits for the restore; other shutdowns hand the
                // wait to the next daemon.
                if unattachable.is_none() {
                    *unattachable = agents.gates.try_owned_operation();
                }
                let wrapper = execution_recovery::Wrapper {
                    controls,
                    notices: hears_restore_waits.then_some(controls),
                    runs_under: agent.as_ref().map(|agent| agent.narrowing),
                    takes_narrowing: *takes_narrowing,
                    skills: skills.as_ref(),
                };
                match execution_recovery::pause(
                    agents,
                    daemon,
                    execution_id,
                    &space.id,
                    incoming,
                    stop,
                    wrapper,
                    unattachable,
                )
                .await?
                {
                    Action::Resume(resumed) => {
                        *handoff_claimed = false;
                        awaiting_started = true;
                        *resuming = true;
                        sent_stop = false;
                        saved_here = false;
                        *stop_asked = AskedStop::None;
                        *stop_resumed = false;
                        let Resumed {
                            ports,
                            narrowing,
                            saved,
                        } = resumed;
                        restored_record = saved.is_some();
                        if let (Some(tracked), Some(narrowing)) = (agent.as_mut(), narrowing) {
                            tracked.narrowing = narrowing;
                        }
                        let executable = crate::installed::started().identity();
                        let resume = Control::Resume {
                            ports,
                            executable,
                            narrowing,
                            saved,
                        };
                        controls.send(&resume).await?;
                    }
                    // The next daemon continues the wait once the wrapper reattaches.
                    Action::Stop(_) if reattach && agents.executions.shutting_down() => {
                        controls.send(&Control::Detach).await?;
                        return Ok(Ended::Detached);
                    }
                    Action::Stop(cancel) => {
                        *restore_cancelled = cancel.unrequested_cause().cloned();
                        controls.send(&cancel.control()).await?;
                    }
                    Action::Finished(exit) => {
                        *stopped = true;
                        return Ok(Ended::Finished(exit));
                    }
                }
            }
        }
    }
}

/// The plan of execution `id` of the space `space_id`, whose wrapper
/// registers again from `place` in `tier`, or the stop that refuses it,
/// with the skill directory its agent's tool reads under that plan.
async fn register_again(
    agents: &Agents,
    daemon: &dyn Daemon,
    id: &ExecutionId,
    space_id: &SpaceId,
    tier: Tier,
    place: Option<ExecutionPlace>,
) -> (Control, Option<SkillDirectory>) {
    match agents
        .reregister_execution(daemon, id, space_id, tier, place)
        .await
    {
        Ok((plan, skills)) => {
            let plan = Box::new(plan);
            (Control::Registered { plan }, skills)
        }
        Err(error) => (refusal(&error), None),
    }
}

/// Whether the wrapper of `id` saved its agent as stopped, as it does when
/// it pauses: a stop reached it. One the store cannot read counts as none.
async fn saved_for_stop(agents: &Agents, id: &ExecutionId) -> bool {
    match agents.saved_of(id).await {
        Ok(saved) => saved.is_some_and(|(_, entry)| matches!(entry.value, SavedValue::Stopped(_))),
        Err(error) => {
            crate::log!("what execution {id} saved is unreadable: {error:#}");
            false
        }
    }
}

/// What decides the control a stop sends to a connected execution.
#[derive(Clone, Copy)]
struct Stopping<'a> {
    execution_id: &'a ExecutionId,
    kind: ExecutionKind,
    /// The execution runs a tracked agent.
    agent: bool,
    recover: bool,
    reattach: bool,
}

/// The control a stop sends and, for an overload stop, its recovery.
struct PreparedStop {
    control: Control,
    recovery: Option<OverloadRecovery>,
    cause: Option<EndCause>,
}

/// Whether an overload stop's agent waits to be restored.
struct OverloadRecovery {
    recovering: bool,
}

/// Choose the control for a stop: an overload stop, a restart, a detach for
/// a daemon shutdown the wrapper outlives, or the execution's stop request.
async fn prepare_stop(agents: &Agents, stopping: Stopping<'_>) -> PreparedStop {
    // A shutdown the wrapper outlives cancels its agent's protection stop,
    // as a recorded stop request does.
    let detaching = stopping.reattach && agents.executions.shutting_down();
    if !detaching && let Some(protection) = agents.agent_overload(stopping.execution_id).await {
        return prepare_overload_stop(agents, stopping, protection);
    }
    // A restart's record outlives a detach, so the next daemon continues it.
    if detaching {
        return PreparedStop {
            control: Control::Detach,
            recovery: None,
            cause: None,
        };
    }
    if agents.restart_requested(stopping.execution_id).await {
        return prepare_restart();
    }
    let request = agents.stop_request(stopping.execution_id).await;
    PreparedStop {
        cause: request.as_ref().map(|request| request.cause.clone()),
        control: requested_stop(request, stopping),
        recovery: None,
    }
}

/// Stop an overloaded agent, recovering it when the execution and current
/// policy allow.
fn prepare_overload_stop(
    agents: &Agents,
    stopping: Stopping<'_>,
    protection: Protection,
) -> PreparedStop {
    // Read the policy now, so a reload applies to running agents.
    let recovering = stopping.recover
        && (!protection.follows_overload_recovery()
            || agents.config.current().machine.overload.recovery.enabled);
    PreparedStop {
        cause: Some(protection.cause.clone()),
        control: Control::OverloadStop {
            recover: recovering,
            reason: protection.cause.to_string(),
            protection,
        },
        recovery: Some(OverloadRecovery { recovering }),
    }
}

/// A restart stops the agent as protection does, so wrappers of every
/// release restore it, and recovers it whatever the overload policy.
fn prepare_restart() -> PreparedStop {
    let protection = Protection::restart();
    PreparedStop {
        cause: Some(protection.cause.clone()),
        control: Control::OverloadStop {
            recover: true,
            reason: protection.cause.to_string(),
            protection,
        },
        recovery: Some(OverloadRecovery { recovering: true }),
    }
}

/// Pause a command whose stop request saves it for `shoal resume`, and stop
/// anything else. Only an agent keeps its place, since only an agent
/// restarts there; any other command ends and returns to its caller.
fn requested_stop(request: Option<StopRequest>, stopping: Stopping<'_>) -> Control {
    let keep_place = stopping.agent && request.as_ref().is_some_and(|request| request.keeps_place);
    match request {
        Some(request)
            if stopping.kind == ExecutionKind::Command && request.saves(stopping.agent) =>
        {
            Control::Pause {
                removed: request.keeps_removed_agents(),
                shutdown: request.before_shutdown(),
                keep_place,
                reason: request.cause.to_string(),
                cause: request.cause,
            }
        }
        request => Control::Stop {
            cause: request.map(|request| request.cause),
            removed: false,
            keep_place,
        },
    }
}

/// Record completion, tell the user about agent exits, and acknowledge the
/// wrapper. `result` is the reported end or the connection's failure.
/// An agent whose restart continues in a new wrapper did not exit: that
/// wrapper starts once this one is acknowledged.
async fn finish(
    agents: &Agents,
    daemon: &dyn Daemon,
    execution: Connected,
    controls: Controls,
    result: Result<Exit>,
    handoff_claimed: bool,
    _operation: OwnedRwLockReadGuard<()>,
) -> Result<()> {
    let Connected {
        id: execution_id,
        kind,
        space,
        agent,
        started,
        resuming,
        stopped,
        stop_cause,
        restore_cancelled,
        memory,
        ..
    } = execution;
    let code = result.as_ref().ok().map(|exit| exit.code);
    let memory = memory.last();
    if let Some(memory) = memory {
        daemon
            .memory()
            .record_scope_memory(&execution_id, memory)
            .await;
    }
    let oom_kills = memory.map_or(0, |memory| memory.oom_kills);
    let mut overload_cause = if agent.is_some() {
        agents
            .agent_overload(&execution_id)
            .await
            .map(|protection| protection.cause)
    } else {
        None
    };
    // A restart whose stop the agent never took saved a handoff for nothing.
    let restarting = agent.is_some() && agents.restart_requested(&execution_id).await;
    let renewed = agent.is_some() && agents.restart_continues_elsewhere(&execution_id).await;
    // Its last session keeps the turn it ended in, which goes with its record.
    let turn = match agent {
        Some(_) => agents.reported_turn(&execution_id).await,
        None => None,
    };
    // A demo's viewer that spawns from here on would outlive the final
    // inventory, so its spawn waits, then finds the execution completing.
    let spawning = daemon.viewers().viewer_spawn_lock(&execution_id);
    let spawning = spawning.lock().await;
    let reported = daemon.demos().reported_end(&execution_id, code).await;
    // Setup instead fails on what it leaves running, and merge runs Git.
    let cleared = if kind == ExecutionKind::Command && result.is_ok() {
        let step = ExecutionState::StoppingSurvivors;
        agents.record_completion_step(&execution_id, step).await;
        agents.stop_exited_processes(daemon, &execution_id).await
    } else {
        None
    };
    // The record goes with the execution, so a start waiting on it learns
    // from the daemon that its command never ran.
    daemon.demos().demo_execution_ending(&execution_id).await;
    (agents.record_completion_step(&execution_id, ExecutionState::Verifying)).await;
    let complete = agents
        .finish_execution_scanned(daemon, execution_id.clone(), kind, reported, cleared)
        .await?;
    drop(spawning);
    daemon.viewers().end_viewer(&execution_id);
    // A wrapper that finished before the agent it resumed started failed to
    // restore it, so its record stays the agent's.
    let failed_restore = result.as_ref().ok().filter(|_| resuming);
    // Before the agent's session ends, since discarding the handoff forgets
    // every row of the execution, the last session an exit saves too.
    if (overload_cause.is_some() || restarting) && !handoff_claimed && complete {
        execution_recovery::discard_handoff(agents, &execution_id).await;
        overload_cause = None;
    }
    if let Some(agent) = &agent
        && result.is_ok()
    {
        let exited = started && !stopped && failed_restore.is_none();
        agents
            .end_agent_session(daemon, &space.id, agent, &execution_id, exited, turn)
            .await;
    }
    // A restore of the agent here that never started leaves its record
    // claimed for it.
    if failed_restore.is_some() {
        execution_recovery::release_restore(agents, &execution_id).await;
    }
    let requeued = if let Some(agent) = &agent
        && let Some(exit) = failed_restore
    {
        restore_failed(agents, daemon, &space, agent, &execution_id, exit).await
    } else {
        false
    };
    if let Some(agent) = agent.as_ref().filter(|_| !requeued && !renewed) {
        // A stop's event records no exit code; its alert still reads the
        // reported one.
        let (kind, event_code) = match stopped {
            true => (EventKind::AgentStopped, None),
            false => (EventKind::AgentExited, code),
        };
        let ended = AgentEvent {
            oom_kills,
            cause: stop_cause.filter(|_| stopped),
            ..agent_event(agent, &execution_id, event_code)
        };
        shoal_daemon_base::events::record_agent(&agents.store, &space.id, kind, ended).await;
        agents
            .notify_agent_exit(
                daemon,
                &space,
                &agent.name,
                code,
                complete,
                overload_cause
                    .as_ref()
                    .map(|cause| crate::control::OverloadEnd {
                        execution: &execution_id,
                        cause,
                        restore_cancelled: restore_cancelled.as_ref(),
                    }),
                oom_kills,
            )
            .await;
    }
    let acknowledged = if result.is_ok() {
        controls.send(&Control::Finished { complete }).await
    } else {
        Ok(())
    };
    if renewed {
        let finished = result.is_ok() && complete;
        agents
            .restart_in_new_wrapper(daemon, &space, &execution_id, finished)
            .await;
    }
    // A bounded hook can outlast the wrapper's acknowledgement deadline.
    if let Some(agent) = agent.filter(|_| !renewed) {
        agents
            .post_agent_exit(daemon, &space, &agent.name, code, complete)
            .await;
    }
    acknowledged?;
    result.map(|_| ())
}

/// The stop that refuses the wrapper's request for `error`.
fn refusal(error: &anyhow::Error) -> Control {
    let cause = EndCause::Refused {
        error: format!("{error:#}"),
    };
    Control::Stop {
        cause: Some(cause),
        removed: false,
        keep_place: false,
    }
}

/// The cause a stop that refuses the wrapper's request names. None for any
/// other control.
fn refusal_cause(control: &Control) -> Option<EndCause> {
    match control {
        Control::Stop { cause, .. } => Some(cause.clone().unwrap_or(EndCause::Unknown)),
        _ => None,
    }
}

/// What a space's log records of the agent that execution `id` runs.
/// What a wrapper's pause reported, with the cause of the stop the daemon
/// sent it, if any.
struct Pause {
    reported: Option<ScopeMemory>,
    ended: Option<SessionEnd>,
    sent: Option<EndCause>,
}

/// Record that `agent`, which `execution` ran in `space`, stopped as its
/// wrapper's `pause` reports. The signal that ended its session stopped it
/// whatever the daemon sent, and an OOM kill counts toward its backoff.
async fn record_pause(
    agents: &Agents,
    space: &SpaceId,
    execution: &ExecutionId,
    agent: &TrackedAgent,
    pause: Pause,
) {
    let oom_kills = pause.reported.map_or(0, |memory| memory.oom_kills);
    let ended = pause.ended.map(|end| EndCause::ended(end, oom_kills));
    if ended == Some(EndCause::OomKill) {
        agents.count_oom_kill(space, execution).await;
    }
    let stopped = AgentEvent {
        oom_kills,
        cause: ended.or(pause.sent),
        ..agent_event(agent, execution, None)
    };
    let kind = EventKind::AgentStopped;
    shoal_daemon_base::events::record_agent(&agents.store, space, kind, stopped).await;
}

fn agent_event(agent: &TrackedAgent, id: &ExecutionId, exit_code: Option<i32>) -> AgentEvent {
    AgentEvent {
        name: agent.name.clone(),
        execution_id: Some(id.to_owned()),
        mode: Some(agent.mode.clone()),
        exit_code,
        oom_kills: 0,
        source: None,
        cause: None,
    }
}

/// Record that the restore of `agent`, stopped as `execution` in `space`,
/// failed with `exit` before the agent started, and queue it again. Returns
/// whether it is queued.
async fn restore_failed(
    agents: &Agents,
    daemon: &dyn Daemon,
    space: &Space,
    agent: &TrackedAgent,
    execution: &ExecutionId,
    exit: &Exit,
) -> bool {
    let failed = agent_event(agent, execution, Some(exit.code));
    let error = exit.error.clone();
    shoal_daemon_base::events::record_restore_failed(&agents.store, &space.id, failed, error).await;
    let error = exit.error.as_deref();
    agents
        .queue_failed_restore(daemon, space, &agent.name, execution, exit.code, error)
        .await
}

/// Keep frame reads alive across control changes so stop/recovery cannot discard
/// a partially received execution event.
async fn read_execution_events(
    reader: tokio::net::unix::OwnedReadHalf,
    encoding: Encoding,
    events: mpsc::Sender<Result<ExecutionEvent>>,
) {
    let mut reader = tokio::io::BufReader::new(reader);
    loop {
        let event = encoding.read::<ExecutionEvent>(&mut reader).await;
        let failed = event.is_err();
        if events.send(event).await.is_err() || failed {
            break;
        }
    }
}

pub mod controls;
mod keepalive;
pub mod registration;
mod start;

pub use controls::Controls;

pub use shoal_daemon_base::merges::RecordChange;

#[cfg(test)]
mod tests;
