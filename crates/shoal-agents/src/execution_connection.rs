//! Long-lived execution connections: the daemon side of the wrapper protocol.
//! Once [`registration`] registers the execution, the wrapper reports its
//! child and completion; the daemon relays stop and recovery controls and
//! records the outcome.
use crate::follow_ups::{Call, FollowUps};
use shoal_daemon_base::slow_record::Unit;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::agent_ends::EndCause;
use shoal_protocol::executions::{Tier, TrackedAgent};
use shoal_protocol::launches::LaunchSource;
use shoal_protocol::slow_units::UnitKind;
use std::sync::Arc;

use shoal_core::ai::SkillDirectory;

use anyhow::{Result, ensure};
use tokio::{
    net::UnixStream,
    sync::{OwnedRwLockReadGuard, mpsc, watch},
    task::JoinSet,
};

use crate::Agents;
use crate::daemon::Daemon;
use crate::executions::ExecutionKind;
use crate::executions::ReattachedExecution;
use crate::executions::decide::{Connection, Numbering};
use crate::model::{ExecutionPlan, Space};
use crate::places::ExecutionPlace;
use crate::process::identity::Identity;
use crate::program_status::Reports;
use crate::protocol;
use crate::protocol::Body;
use crate::protocol::Envelope;
use crate::protocol::ErrorCode;
use crate::protocol::ExecutionEvent;
use crate::protocol::Reattach;
use crate::protocol::Response;
use crate::protocol::ScopeMemory;
use crate::saved_agents::pauses::Ending;
use crate::state::ExecutionState;
use keepalive::keeping_alive;
use registration::Registered;
use relay::LastEvent;
use shoal_daemon_base::callers::Caller;
use shoal_daemon_base::events::AgentEvent;
use shoal_daemon_base::events::EventKind;
use shoal_protocol::space_names::SpaceSelector;

pub use crate::executions::decide::Exit;

pub struct ExecutionContext {
    pub space: SpaceSelector,
    pub worktree: Option<shoal_ids::worktree_ids::WorktreeId>,
    pub wrapper: Identity,
    pub kind: ExecutionKind,
    pub agent: Option<TrackedAgent>,
    pub recover: bool,
    pub reattach: bool,
    /// It runs a CI job the daemon's runner claimed.
    pub job: bool,
    /// The job runs under a jobserver its wrapper holds.
    pub jobserver: bool,
    pub shoal_run: bool,
    /// It pushes for the workspace, as Shoal's own Git operation.
    pub publish: bool,
    /// The starting queue entry whose slot this agent takes over.
    pub queue_entry: Option<shoal_ids::queue_entry_ids::QueueEntryId>,
    /// The demo the command runs.
    pub demo: Option<shoal_protocol::demos::Launch>,
    /// Where the wrapper runs in a terminal host.
    pub origin: Option<shoal_terminal::sessions::Origin>,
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
    /// What the wrapper knows of its space's number.
    numbering: Numbering,
    /// Its caller may restore the space's stopped agents, so its start takes
    /// what it restores that no claim holds, as once a daemon restart
    /// released its resume's claim.
    restores_unclaimed: bool,
    /// Where the connection stands, as its decisions leave it.
    connection: Connection,
    /// The wrapper reattached waiting for its agent's restore, whose wait
    /// this connection continues.
    continues_wait: bool,
    stop: watch::Receiver<bool>,
    /// What the execution changes in the merge records once it ends.
    records: Option<RecordChange>,
    /// What made the launch whose queue entry the agent took over, which
    /// its start records.
    source: Option<LaunchSource>,
    /// The skill directory the agent's tool read under this daemon's latest
    /// plan, which a resume starts it with again; none for a wrapper that
    /// reattached, whose plan an earlier daemon gave.
    skills: Option<SkillDirectory>,
    /// The grants admission makes the jobserver of its CI job.
    job_grants: Option<job_tokens::Grants>,
}

/// How the wrapper's connection ended.
enum Ended {
    /// The wrapper reported its exit, which ends its agent for a stop when
    /// `stopped`.
    Finished { exit: Exit, stopped: bool },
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
        return registration::cancel(&agents, &*daemon, execution).await;
    }
    serve(stream, &agents, &*daemon, execution, None, operation).await
}

/// Restore a wrapper's connection after a daemon restart, then serve it like
/// any other, sending it only the controls the
/// protocol its request's `envelope` names reads. A refusal tells the wrapper
/// to stop its command.
pub async fn reattach(
    mut stream: UnixStream,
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
            return protocol::write(&mut stream, &refusal).await;
        }
    };
    // Only an agent's wrapper registers again, and no push runs one.
    let tier = crate::executions::tier::Runs {
        kind: ExecutionKind::Command,
        agent: request.agent.is_some(),
        publish: false,
    }
    .tier();
    let waiting = request.awaiting_restore.is_some();
    let connection = Connection::reattached(stopping, request.agent.is_some(), waiting);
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
        // Its agent started before the daemon restarted.
        unqueued: false,
        hears_restore_waits: envelope.protocol >= protocol::RESTORE_WAITS,
        takes_narrowing: envelope.protocol >= protocol::RESUME_NARROWING,
        reports_status: request.reports_status,
        numbering: request
            .space_number
            .map_or(Numbering::Unheard, Numbering::Known),
        // Its start was recorded before the daemon restarted.
        restores_unclaimed: false,
        connection,
        continues_wait: waiting,
        stop,
        records: None,
        source: None,
        skills: None,
        // Its first report of its tokens says it runs a jobserver.
        job_grants: None,
    };
    serve(
        stream,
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
    agents: &Agents,
    daemon: &dyn Daemon,
    mut execution: Connected,
    response: Option<Response>,
    operation: OwnedRwLockReadGuard<()>,
) -> Result<()> {
    let (reader, mut writer) = stream.into_split();
    let (events, mut incoming) = mpsc::channel(4);
    let mut readers = JoinSet::new();
    readers.spawn(read_execution_events(reader, events));
    let mut unattachable = execution.connection.holds_updates().then_some(operation);
    let responded = match &response {
        Some(response) => protocol::write(&mut writer, response).await,
        None => Ok(()),
    };
    let controls = Controls::new(writer);
    let last = match responded {
        Ok(()) => {
            let relaying = Relaying {
                agents,
                daemon,
                controls: &controls,
                incoming: &mut incoming,
                hold: &mut unattachable,
            };
            relay_reporting(relaying, &mut execution).await
        }
        Err(error) => Err(error),
    };
    readers.abort_all();
    if execution.job_grants.is_some() {
        agents.agent_queue.job_ended(&execution.space.id);
    }
    end_connection(agents, daemon, execution, controls, last, unattachable).await
}

async fn end_connection(
    agents: &Agents,
    daemon: &dyn Daemon,
    execution: Connected,
    controls: Controls,
    last: Result<LastEvent>,
    unattachable: Option<OwnedRwLockReadGuard<()>>,
) -> Result<()> {
    let (result, timing) = match last {
        Ok(LastEvent { result, timing }) => (result, Some(timing)),
        Err(error) => (Err(error), None),
    };
    let completion = complete(agents, daemon, execution, controls, result, unattachable);
    match timing {
        Some(mut timing) => {
            let result = timing.run(&None, completion).await;
            agents.slow_record.record(timing).await;
            result
        }
        None => completion.await,
    }
}

async fn complete(
    agents: &Agents,
    daemon: &dyn Daemon,
    mut execution: Connected,
    controls: Controls,
    result: Result<Ended>,
    unattachable: Option<OwnedRwLockReadGuard<()>>,
) -> Result<()> {
    // The Git gate the registration holds keeps the default branch as the
    // execution left it until the records and the lookup of a pushed merge's
    // runs follow it.
    if let Some(change) = execution.records.take()
        && !matches!(result, Ok(Ended::Detached))
    {
        agents
            .follow_up(daemon, FollowUps::call(Call::Merge(change)))
            .await;
    }
    let (result, stopped) = match result {
        Ok(Ended::Detached) => {
            agents.detach_execution(daemon, &execution.id).await;
            return Ok(());
        }
        Ok(Ended::Finished { exit, stopped }) => {
            (agents.record_completion_step(&execution.id, ExecutionState::Finished)).await;
            (Ok(exit), stopped)
        }
        Err(error) => (Err(error), false),
    };
    let operation = match unattachable {
        Some(operation) => operation,
        None => match agents.gates.try_owned_operation() {
            Some(operation) => operation,
            // An update is restarting the daemon; the wrapper reports its
            // exit to the replacement.
            None if execution.reattach && result.is_ok() => {
                agents.detach_execution(daemon, &execution.id).await;
                return Ok(());
            }
            None => agents.gates.owned_operation().await,
        },
    };
    let outcome = finish::Outcome { result, stopped };
    finish::finish(agents, daemon, execution, controls, outcome, operation).await
}

/// What the relay reads and changes besides the execution.
struct Relaying<'a> {
    agents: &'a Agents,
    daemon: &'a dyn Daemon,
    controls: &'a Controls,
    incoming: &'a mut mpsc::Receiver<Result<ExecutionEvent>>,
    hold: &'a mut Option<OwnedRwLockReadGuard<()>>,
}

/// Relay as [`relay::relay`] does, with the space's status reports going
/// out beside it once the wrapper says its terminal reads them, until the
/// relay ends.
async fn relay_reporting(relaying: Relaying<'_>, execution: &mut Connected) -> Result<LastEvent> {
    let Relaying {
        agents,
        daemon,
        controls,
        incoming,
        hold,
    } = relaying;
    let (wants_reports, wanted) = watch::channel(execution.reports_status);
    let (ending, ended) = watch::channel(false);
    let reports = Reports {
        space: execution.space.clone(),
        execution: execution.id.clone(),
        agent: execution.agent.as_ref().map(|agent| agent.name.clone()),
    };
    let id = execution.id.clone();
    let cancels = agents.turn_cancels.forward(&id, controls, ended.clone());
    let relayed = async {
        let relay = relay::Relay {
            agents,
            daemon,
            controls,
            wants_reports: &wants_reports,
            incoming,
            hold,
        };
        let result = relay::relay(relay, execution).await;
        // A report being sent goes out whole before the connection's end.
        ending.send_replace(true);
        result
    };
    let (result, (), ()) = tokio::join!(
        relayed,
        reports.run(agents, daemon, controls, wanted, ended),
        cancels
    );
    result
}

/// The plan of execution `id` of the space `space_id`, whose wrapper
/// registers again from `place` in `tier`, or why it may not, with the skill
/// directory its agent's tool reads under that plan.
async fn register_again(
    agents: &Agents,
    daemon: &dyn Daemon,
    id: &ExecutionId,
    space_id: &SpaceId,
    tier: Tier,
    place: Option<ExecutionPlace>,
) -> (Result<Box<ExecutionPlan>, String>, Option<SkillDirectory>) {
    match agents
        .reregister_execution(daemon, id, space_id, tier, place)
        .await
    {
        Ok((plan, skills)) => (Ok(Box::new(plan)), skills),
        Err(error) => (Err(format!("{error:#}")), None),
    }
}

/// What a wrapper's pause reported, with the cause of the stop the daemon
/// sent it, if any.
struct RecordedPause {
    reported: Option<ScopeMemory>,
    ended: Option<Ending>,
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
    pause: RecordedPause,
) {
    let oom_kills = pause.reported.map_or(0, |memory| memory.oom_kills);
    let ended = pause.ended.map(|ending| ending.cause(oom_kills));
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

/// Keep frame reads alive across control changes so stop/recovery cannot discard
/// a partially received execution event.
async fn read_execution_events(
    reader: tokio::net::unix::OwnedReadHalf,
    events: mpsc::Sender<Result<ExecutionEvent>>,
) {
    let mut reader = tokio::io::BufReader::new(reader);
    loop {
        let event = protocol::read::<ExecutionEvent>(&mut reader).await;
        let failed = event.is_err();
        if events.send(event).await.is_err() || failed {
            break;
        }
    }
}

pub mod controls;
mod finish;
mod job_tokens;
mod keepalive;
mod records;
pub mod registration;
mod relay;
mod start;
pub mod turn_cancels;

pub use controls::Controls;

pub use shoal_daemon_base::merges::RecordChange;

#[cfg(test)]
mod tests;
