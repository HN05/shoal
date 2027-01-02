//! The daemon's answers to [`AgentMethod`] requests, who may send them, and
//! what each requires of the space it acts on.
use shoal_ids::execution_ids::ExecutionId;
use std::sync::Arc;

use anyhow::{Result, bail, ensure};

use super::super::{
    Manager,
    alerts::ensure_tells,
    answer::Answer,
    scope::{Caller, Need, Reading, Scoped, confine_target},
    target_checks::{AgentEvent, Checked, TargetCheck},
};
use crate::{
    protocol::{AgentMethod, Body, ExpectedTurn, WaitingUpdates, WakeEnd, WokenTurn},
    state::AgentState,
    time::UnixTime,
};
use shoal_protocol::progress::ProgressChange;
use shoal_protocol::{executions::FailedTurn, space_names::SpaceSelector, threads::ThreadNumber};

pub(super) async fn handle(
    manager: &Arc<Manager>,
    method: AgentMethod,
    caller: &Caller,
) -> Result<Answer> {
    Ok(Answer::Body(match method {
        AgentMethod::AwaitAgentWake {
            workspace,
            due,
            hooked,
        } => {
            let manager = manager.clone();
            return Ok(Answer::wait(async move {
                manager
                    .wait_agent_wake(&workspace, due, hooked.as_ref())
                    .await?;
                Ok(Body::Ok)
            }));
        }
        AgentMethod::ListAgents => {
            let agents = manager.agents.running_agents().await?;
            Body::RunningAgents(
                manager
                    .coordination
                    .visible_agents(&**manager, caller, agents)
                    .await?,
            )
        }
        AgentMethod::SpaceAgents { space } => {
            Body::RunningAgents(manager.agents.space_agents(&**manager, &space).await?)
        }
        AgentMethod::CheckInterrupt { space } => {
            (manager.agents).check_interrupt(&**manager, &space).await?;
            Body::Ok
        }
        AgentMethod::InterruptTurns { space, expected } => {
            let expected = match expected {
                Some(expected) => Some(expected_turn(manager, caller, expected).await?),
                None => None,
            };
            let interrupted = manager
                .agents
                .interrupt_turns(&**manager, &space, expected.as_ref());
            Body::InterruptedTurns(interrupted.await?)
        }
        AgentMethod::WaitAgentUpdates { space } => {
            let manager = manager.clone();
            return Ok(Answer::wait(async move {
                Ok(Body::PrUpdates(
                    manager.links.wait_space_updates(&*manager, &space).await?,
                ))
            }));
        }
        AgentMethod::AcknowledgePrUpdates {
            space,
            deliveries,
            messages,
            leftovers,
        } => {
            (manager.agents)
                .acknowledge_delivery(&**manager, &space, deliveries, messages, &leftovers)
                .await?;
            Body::Ok
        }
        AgentMethod::SetAgentState {
            workspace,
            state,
            session,
            turn_end,
            made,
        } => {
            ensure!(
                turn_end.is_none() || state == AgentState::Idle,
                "only an idle report ends a turn"
            );
            Body::AgentStatus(
                manager
                    .agents
                    .report_agent_state(
                        &**manager,
                        &workspace,
                        state,
                        execution(caller),
                        session,
                        turn_end,
                        made,
                    )
                    .await?,
            )
        }
        AgentMethod::SetProgress { space, change } => {
            if let ProgressChange::AddBlocker { .. } = change {
                // Its notice that it is blocked reaches the coordinator.
                ensure_tells(&manager.store.state(), &caller.space_id)?;
            }
            let reported =
                (manager.spaces).report_progress(&**manager, &caller.space_id, &space, change);
            Body::Progress(reported.await?)
        }
        AgentMethod::Progress { space } => Body::Progress(manager.visible_progress(&space).await?),
        AgentMethod::Sleep {
            space,
            sleep,
            timer,
            interrupt,
        } => Body::Slept(
            manager
                .agents
                .request_sleep(&**manager, &space, sleep, timer, interrupt)
                .await?,
        ),
        AgentMethod::StartWokenTurn { workspace } => Body::WokenTurn(WokenTurn {
            starts: manager
                .agents
                .start_woken_turn(&**manager, &workspace, execution(caller))
                .await?,
        }),
        AgentMethod::ReportTurnFailure {
            workspace,
            failure,
            resets_at,
            session,
            execution: reported,
            turn_end,
            made,
        } => Body::AgentStatus(
            manager
                .agents
                .report_turn_failure(
                    &**manager,
                    &workspace,
                    FailedTurn { failure, resets_at },
                    execution(caller).or(reported),
                    session,
                    turn_end,
                    made,
                )
                .await?,
        ),
        AgentMethod::ReportSubagent { space, change } => {
            manager
                .agents
                .report_subagent(
                    &**manager,
                    &space,
                    execution(caller),
                    change,
                    UnixTime::now(),
                )
                .await?;
            Body::Ok
        }
        AgentMethod::ReportSubagentRequest { space, execution } => {
            manager
                .agents
                .report_subagent_request(&**manager, &space, execution, UnixTime::now())
                .await?;
            Body::Ok
        }
        AgentMethod::ReportWakeEnd { space, ended } => {
            if let WakeEnd::Failed { error } = &ended {
                (manager.agents)
                    .note_failed_wake(&**manager, &space, error)
                    .await?;
            }
            manager
                .links
                .report_wake_end(&**manager, &space, &ended)
                .await?;
            Body::Ok
        }
        AgentMethod::ReportUpstreamReset {
            workspace,
            execution,
            resets_at,
        } => {
            manager
                .agents
                .report_upstream_reset(&**manager, &workspace, execution, resets_at)
                .await?;
            Body::Ok
        }
        AgentMethod::ReportUpstreamLimit {
            workspace,
            execution,
            limit,
        } => {
            manager
                .agents
                .report_upstream_limit(&**manager, &workspace, execution, limit)
                .await?;
            Body::Ok
        }
        AgentMethod::ReportUpstreamAnswered {
            workspace,
            execution,
            key,
        } => {
            manager
                .agents
                .report_upstream_answered(&**manager, &workspace, execution, key)
                .await?;
            Body::Ok
        }
        AgentMethod::ReportJobContainers { space, created } => {
            let space = manager.spaces.space(&space).await?;
            (manager.runner)
                .record_created_job_containers(&space.id, created.into())
                .await?;
            Body::Ok
        }
        AgentMethod::ReportProxyRetry {
            workspace,
            execution,
            retry,
        } => {
            manager
                .agents
                .report_proxy_retry(&**manager, &workspace, execution, retry)
                .await?;
            Body::Ok
        }
        AgentMethod::ReportInput {
            workspace,
            execution,
            at,
        } => {
            manager
                .agents
                .report_input(&**manager, &workspace, &execution, at)
                .await?;
            Body::Ok
        }
        AgentMethod::ReportTyping {
            workspace,
            execution,
        } => {
            manager
                .agents
                .report_typing(&**manager, &workspace, &execution)
                .await?;
            Body::Ok
        }
        AgentMethod::ReportAttach { space } => {
            manager
                .agents
                .record_user_interaction(&**manager, caller, &space)
                .await;
            Body::Ok
        }
        AgentMethod::RestartAgent {
            space,
            agent,
            restart,
        } => Body::Restart(
            manager
                .agents
                .restart_space(&**manager, caller, &space, agent.as_ref(), restart)
                .await?,
        ),
        AgentMethod::CancelRestart { space } => {
            Body::CancelledRestart(manager.agents.cancel_restart(&**manager, &space).await?)
        }
        AgentMethod::ResumeAgent { space, resume } => Body::Resume(
            manager
                .agents
                .resume_space(&**manager, caller, &space, resume)
                .await?,
        ),
        AgentMethod::AgentSession { space } => Body::AgentSession(
            manager
                .agents
                .agent_session(&**manager, &space, caller.execution_id())
                .await?,
        ),
        AgentMethod::GitCredential { host } => {
            Body::GitCredential(manager.forges.agent_git_credential(caller, &host).await?)
        }
        AgentMethod::AgentUpdates { space } => {
            Body::PrUpdates(manager.links.agent_updates(&**manager, &space).await?)
        }
        AgentMethod::UpdatesWaiting { space } => Body::WaitingUpdates(WaitingUpdates {
            waiting: manager.updates_waiting(&space).await?,
        }),
    }))
}

impl Checked for AgentMethod {
    fn target_check(&self) -> Option<TargetCheck> {
        match self {
            Self::SetAgentState { .. }
            | Self::SetProgress { .. }
            | Self::Progress { .. }
            | Self::Sleep { .. }
            | Self::StartWokenTurn { .. }
            | Self::ReportTurnFailure { .. }
            | Self::ReportSubagent { .. }
            | Self::ReportSubagentRequest { .. }
            | Self::ReportWakeEnd { .. }
            | Self::ReportProxyRetry { .. }
            | Self::ReportUpstreamReset { .. }
            | Self::ReportUpstreamLimit { .. }
            | Self::ReportUpstreamAnswered { .. }
            | Self::ReportInput { .. }
            | Self::ReportTyping { .. }
            | Self::ReportAttach { .. }
            | Self::AwaitAgentWake { .. }
            | Self::SpaceAgents { .. }
            | Self::CancelRestart { .. }
            | Self::AgentSession { .. }
            | Self::AgentUpdates { .. }
            | Self::WaitAgentUpdates { .. }
            | Self::UpdatesWaiting { .. }
            | Self::AcknowledgePrUpdates { .. } => Some(TargetCheck::Space),
            Self::ReportJobContainers { .. } => Some(TargetCheck::JobSpace),
            Self::RestartAgent { .. } => Some(TargetCheck::Agent(AgentEvent::Restart)),
            Self::ResumeAgent { .. } => Some(TargetCheck::Agent(AgentEvent::Resume)),
            Self::CheckInterrupt { .. } | Self::InterruptTurns { .. } => {
                Some(TargetCheck::RunningSpace)
            }
            Self::GitCredential { .. } | Self::ListAgents => None,
        }
    }
}

impl Scoped for AgentMethod {
    async fn scope(
        &mut self,
        manager: &Manager,
        caller: &Caller,
    ) -> Result<Option<&mut SpaceSelector>> {
        Ok(match self {
            AgentMethod::GitCredential { .. } => None,
            // The handler narrows the list to the agents below the caller's
            // space.
            AgentMethod::ListAgents => None,
            AgentMethod::AwaitAgentWake { workspace, .. } => Some(workspace),
            AgentMethod::AgentSession { space }
            | AgentMethod::AgentUpdates { space }
            | AgentMethod::UpdatesWaiting { space }
            | AgentMethod::WaitAgentUpdates { space }
            | AgentMethod::ReportWakeEnd { space, .. }
            | AgentMethod::Progress { space }
            | AgentMethod::Sleep { space, .. }
            | AgentMethod::AcknowledgePrUpdates { space, .. } => Some(space),
            AgentMethod::ReportTurnFailure {
                execution: Some(_), ..
            } => bail!("workspace processes report a failed turn only for their own execution"),
            // Only the agent's wrapper, which runs its proxy, reports it.
            AgentMethod::ReportProxyRetry { .. }
            | AgentMethod::ReportSubagentRequest { .. }
            | AgentMethod::ReportUpstreamReset { .. }
            | AgentMethod::ReportUpstreamLimit { .. }
            | AgentMethod::ReportUpstreamAnswered { .. } => {
                bail!("workspace processes cannot report what a proxy learns")
            }
            // Only the CI job's wrapper sees what the runtime creates, and a
            // removal deletes whatever the job's record names.
            AgentMethod::ReportJobContainers { .. } => {
                bail!("workspace processes cannot report what a CI job's runtime creates")
            }
            // Only the agent's wrapper reads the keys of its terminal.
            AgentMethod::ReportInput { .. } => {
                bail!("workspace processes cannot report the keys an agent reads")
            }
            // Only the user attaches; a scoped report counts for nothing.
            AgentMethod::ReportAttach { space } => Some(space),
            // A report claims the workspace for the reporting agent, which
            // would keep a child's events from reaching its coordinator.
            AgentMethod::SetAgentState { workspace, .. }
            | AgentMethod::ReportSubagent {
                space: workspace, ..
            }
            | AgentMethod::StartWokenTurn { workspace }
            | AgentMethod::ReportTurnFailure { workspace, .. } => Some(workspace),
            // A coordinator removes what blocks a space below its own; a
            // space sets the rest of its progress itself.
            AgentMethod::SetProgress { space, .. } => Some(space),
            // A scoped process lists, interrupts and restarts the agents
            // below its own.
            AgentMethod::SpaceAgents { space }
            | AgentMethod::CheckInterrupt { space }
            | AgentMethod::InterruptTurns { space, .. }
            | AgentMethod::ReportTyping {
                workspace: space, ..
            }
            | AgentMethod::RestartAgent { space, .. }
            | AgentMethod::CancelRestart { space } => Some(space),
            // Whoever stopped them, as the restores it queues.
            AgentMethod::ResumeAgent { space, resume } => {
                confine_target(manager, caller, space, Need::Below).await?;
                if resume.now {
                    (manager.coordination)
                        .authorize_start_ahead_of_queue(manager, caller, "resume", space)
                        .await?;
                } else if resume.alone {
                    // A last session it resumes alone starts past the limits
                    // only where it may without asking.
                    resume.alone = (manager.coordination)
                        .starts_ahead_of_queue(manager, caller, space)
                        .await?;
                }
                Some(space)
            }
        })
    }

    fn need(&self) -> Need {
        match self {
            AgentMethod::UpdatesWaiting { .. }
            | AgentMethod::Progress { .. }
            | AgentMethod::ListAgents => Need::ReadControlled(Reading::Only),
            AgentMethod::AgentUpdates { .. } | AgentMethod::GitCredential { .. } => {
                Need::ReadControlled(Reading::Recording)
            }
            AgentMethod::SetProgress {
                change: ProgressChange::RemoveBlocker { .. },
                ..
            }
            | AgentMethod::Sleep {
                interrupt: false, ..
            }
            | AgentMethod::ReportSubagentRequest { .. }
            | AgentMethod::ReportWakeEnd { .. }
            | AgentMethod::ReportProxyRetry { .. }
            | AgentMethod::ReportUpstreamReset { .. }
            | AgentMethod::ReportUpstreamLimit { .. }
            | AgentMethod::ReportUpstreamAnswered { .. }
            | AgentMethod::ReportJobContainers { .. }
            | AgentMethod::ReportInput { .. }
            | AgentMethod::ReportAttach { .. }
            | AgentMethod::AwaitAgentWake { .. }
            | AgentMethod::AgentSession { .. }
            | AgentMethod::WaitAgentUpdates { .. }
            | AgentMethod::RestartAgent { .. }
            | AgentMethod::CancelRestart { .. }
            | AgentMethod::AcknowledgePrUpdates { .. } => Need::Control,
            AgentMethod::SetProgress { .. }
            | AgentMethod::SetAgentState { .. }
            | AgentMethod::StartWokenTurn { .. }
            | AgentMethod::ReportTurnFailure { .. }
            | AgentMethod::ReportSubagent { .. } => Need::Own,
            AgentMethod::ReportTyping { .. }
            | AgentMethod::SpaceAgents { .. }
            | AgentMethod::Sleep {
                interrupt: true, ..
            }
            | AgentMethod::CheckInterrupt { .. }
            | AgentMethod::InterruptTurns { .. }
            | AgentMethod::ResumeAgent { .. } => Need::Below,
        }
    }
}

/// The tracked execution a report comes from.
fn execution(caller: &Caller) -> Option<ExecutionId> {
    caller.execution_id().cloned()
}

/// The turn `expected` names, with its thread's canonical number: the full
/// number a space record gives, else that of the thread of `caller`'s own
/// space it names.
async fn expected_turn(
    manager: &Arc<Manager>,
    caller: &Caller,
    expected: ExpectedTurn,
) -> Result<shoal_agents::control::interrupts::ExpectedTurn> {
    let thread = match expected.thread {
        ThreadNumber::Full(number) => number,
        own @ ThreadNumber::Own(_) => (manager.coordination)
            .readable_thread(&**manager, caller, own)
            .await?
            .canonical(),
    };
    Ok(shoal_agents::control::interrupts::ExpectedTurn {
        thread,
        turn: expected.turn,
    })
}
