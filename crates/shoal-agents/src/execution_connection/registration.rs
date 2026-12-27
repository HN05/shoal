//! Registering a wrapper's execution: the checks and reservations before its
//! command may run, and forgetting a registration its wrapper never received.
use crate::follow_ups::{Call, FollowUps};
use std::sync::Arc;

use anyhow::Result;
use tokio::sync::watch;

use super::RecordChange;
use super::{Connected, ExecutionContext};
use crate::Agents;
use crate::daemon::Daemon;
use crate::executions::ExecutionKind;
use crate::executions::ExecutionRequest;
use crate::executions::StartedExecution;
use crate::log;
use crate::model::{ExecutionPlan, Space};
use crate::places::ExecutionPlace;
use crate::protocol::Body;
use crate::protocol::ErrorCode;
use crate::queue::state::JobserverKnown;
use shoal_core::ai::SkillDirectory;
use shoal_daemon_base::gates::Gate;
use shoal_protocol::approvals::Undecided;
use shoal_protocol::executions::TrackedAgent;

/// An execution the daemon registered, with the plan its wrapper runs.
pub struct Registered {
    pub execution: Connected,
    pub plan: ExecutionPlan,
    /// Kept until the execution ends.
    pub git_guard: Option<Gate>,
}

/// Install Shoal's skills for the AI tool `agent` launches, under the
/// settings of `space` and with the environment `plan` gives its command;
/// the skill directory the tool reads, if it receives skills.
async fn install_skills(
    daemon: &dyn Daemon,
    agent: &TrackedAgent,
    space: &Space,
    plan: &ExecutionPlan,
) -> Option<SkillDirectory> {
    match daemon.settings().space_settings(space).await {
        Ok(settings) => {
            let skills = daemon.skills();
            (skills.install_skills(&agent.name, &settings, &plan.environment)).await
        }
        Err(error) => {
            log!("skills for {}: {error:#}", agent.name);
            None
        }
    }
}

/// Register the execution `context` asks for, or the body that refuses it.
pub async fn register(
    agents: &Arc<Agents>,
    daemon: &dyn Daemon,
    context: ExecutionContext,
) -> Result<Registered, Box<Body>> {
    let ExecutionContext {
        space,
        worktree,
        wrapper,
        kind,
        agent,
        recover,
        reattach,
        job,
        jobserver,
        shoal_run,
        cache_claim,
        publish,
        queue_entry,
        demo,
        origin,
        merge,
        caller,
    } = context;
    let refused = |error: anyhow::Error| {
        Box::new(Body::error(
            ErrorCode::ExecutionFailed,
            format!("{error:#}"),
        ))
    };
    let target = agents.space_running(daemon, &space, worktree.as_ref());
    let target = target.await.map_err(refused)?;
    // A command that cannot reattach would stop with the daemon, so an exit
    // that waits for such commands holds new ones back, except the setup or
    // merge of an operation it already waits for.
    if !reattach
        && !agents.operations.runs_in(&target)
        && let Err(exiting) = agents.gates.admit()
    {
        return Err(Box::new(Body::error(exiting.code(), &exiting)));
    }
    let tracks_agent = kind == ExecutionKind::Command && agent.is_some();
    let giver = &caller;
    if let Some(agent) = &agent {
        (daemon
            .permissions()
            .ensure_agent_held(giver, &space, &agent.mode, &agent.narrowing))
        .await
        .map_err(refused)?;
    }
    // An agent may meet a conversion in progress, of either kind of space.
    let admitted = match tracks_agent {
        true => Some(agents.admit_agent(daemon, &space).await.map_err(refused)?),
        false => None,
    };
    let takes_entry = tracks_agent.then_some(queue_entry.as_ref()).flatten();
    // An agent takes its launch's reservation of the workspace's one agent,
    // and one without a launch must find no launch holding it.
    let reserved = match (takes_entry, tracks_agent) {
        (Some(entry), _) => Some(agents.reserve_queue_entry(entry).await.map_err(refused)?),
        (None, true) => Some(
            agents
                .reserve_worker(daemon, &space)
                .await
                .map_err(refused)?,
        ),
        (None, false) => None,
    };
    let request = ExecutionRequest {
        demo,
        place: origin.map(|origin| ExecutionPlace {
            origin,
            agent: agent.is_some(),
        }),
        merge,
        agent: tracks_agent,
        job,
        publish,
        shoal_run,
        cache_claim,
        stops_with_daemon: !reattach,
        worktree,
    };
    let begun = agents
        .begin_execution_placed(daemon, &space, Some(wrapper), kind, &caller, request)
        .await;
    let StartedExecution {
        plan,
        space,
        stop,
        _git_guard,
    } = match begun {
        Ok(begun) => begun,
        Err(error) => {
            return Err(match error.downcast::<Undecided>() {
                Ok(Undecided(request)) => {
                    agents
                        .follow_up(daemon, FollowUps::call(Call::Approval(request.clone())))
                        .await;
                    Box::new(Body::ApprovalRequest(request))
                }
                Err(error) => refused(error),
            });
        }
    };
    let skills = match agent.as_ref().filter(|_| tracks_agent) {
        Some(agent) => {
            agents.install_python().await;
            install_skills(daemon, agent, &space, &plan).await
        }
        None => None,
    };
    let source = match agent.as_ref().filter(|_| tracks_agent) {
        Some(agent) => {
            let tracked = (&plan.id, agent, recover);
            let tracking = agents.track_registered_agent(daemon, &space, tracked, takes_entry);
            match tracking.await {
                Ok(source) => source,
                Err(error) => {
                    forget_untracked(agents, daemon, &plan, kind).await;
                    return Err(refused(error));
                }
            }
        }
        None => None,
    };
    // Released before the restart waits for the space's item claim, which
    // completion holds while it waits for queue admission.
    drop(reserved);
    drop(admitted);
    if kind == ExecutionKind::Command
        && agent
            .as_ref()
            .is_some_and(|agent| agent.new_session.is_some())
    {
        restart_watches(daemon, &space, stop.clone()).await;
    }
    let restores_unclaimed = caller.restores_in(&space.id);
    let job_grants = (job && jobserver)
        .then(|| super::job_tokens::run_job(agents, &space.id, JobserverKnown::Offered));
    let execution = Connected {
        id: plan.id.clone(),
        kind,
        tier: plan.tier,
        space,
        agent,
        recover,
        reattach,
        unqueued: takes_entry.is_none(),
        // Registration requires this daemon's protocol.
        hears_restore_waits: true,
        takes_narrowing: true,
        // Its child's start says whether it does.
        reports_status: false,
        numbering: crate::executions::decide::Numbering::Known(plan.space.number),
        restores_unclaimed,
        connection: crate::executions::decide::Connection::registered(),
        continues_wait: None,
        stop,
        records: RecordChange::of(&plan),
        source,
        skills,
        job_grants,
    };
    Ok(Registered {
        execution,
        plan,
        git_guard: _git_guard,
    })
}

/// Forget the execution of `plan`, whose agent the store refused to track,
/// so its wrapper runs nothing and a queue entry that started it fails with
/// the wrapper's report.
async fn forget_untracked(
    agents: &Agents,
    daemon: &dyn Daemon,
    plan: &ExecutionPlan,
    kind: ExecutionKind,
) {
    if let Err(error) = agents.cancel_execution(daemon, &plan.id, kind).await {
        log!("untracked execution {} not forgotten: {error:#}", plan.id);
    }
}

/// Restart the watches of `space`, whose agent begins a new session, before
/// the agent runs: what its items held by then is history, which its first
/// message points it to. A `stop` meanwhile ends the restart, so the
/// connection relays it; the agent it stops needs no watches.
async fn restart_watches(
    daemon: &dyn Daemon,
    space: &crate::model::Space,
    stop: watch::Receiver<bool>,
) {
    if let Err(error) = daemon.links().restart_watches(&space.id, stop).await {
        log!("{}'s watches not restarted: {error:#}", space.name);
    }
}

/// Whether the daemon forgets `execution` when its wrapper never received
/// the registration, rather than recording a disconnected wrapper. Setup
/// and merge run nothing before the wrapper has their plan; a command may track an agent or a demo, whose disconnect has its own path.
pub fn cancels_undelivered(execution: &Connected) -> bool {
    execution.kind != ExecutionKind::Command
}

/// Forget the registered `execution`, whose wrapper left before it received
/// its plan, so its command never ran.
pub async fn cancel(agents: &Agents, daemon: &dyn Daemon, execution: Connected) -> Result<()> {
    log!(
        "{} execution {} in {} was not delivered: its wrapper left before the daemon registered it",
        execution.kind,
        execution.id,
        &execution.space.name
    );
    agents
        .cancel_execution(daemon, &execution.id, execution.kind)
        .await
}

#[cfg(test)]
mod tests;
