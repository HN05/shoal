//! Requests about the agents running in a space.
use anyhow::Result;
use shoal_protocol::agents::GitCredential;

use shoal_ids::execution_ids::ExecutionId;

use crate::connection::{Daemon, Prepared, call, open, request};
use shoal_ids::agent_session_ids::AgentSessionId;
use shoal_protocol::space_names::SpaceSelector;
use shoal_protocol::{
    executions::FailedTurn,
    model::{
        AgentRestart, AgentResume, AgentSession, AgentStatus, RestartOutcome, ResumeOutcome,
        RunningAgent,
    },
    protocol::{AgentMethod, SubagentChange, TurnEnd, WakeEnd, WokenTurn},
    state::AgentState,
};

/// Record `state` for the agent of `workspace`, running `session`, as a
/// hook `made` it; `turn_end` reports the turn that ended with it.
pub async fn set_state(
    daemon: &impl Daemon,
    workspace: SpaceSelector,
    state: AgentState,
    session: Option<AgentSessionId>,
    turn_end: Option<TurnEnd>,
    made: Option<std::time::SystemTime>,
) -> Result<AgentStatus> {
    let method = AgentMethod::SetAgentState {
        workspace,
        state,
        session,
        turn_end,
        made,
    };
    request(daemon, method).await
}

/// Record the agent of `workspace` working on the turn a hook starts with
/// the updates it delivers, a wake hook's or a prompt's.
/// Whether the turn starts: a stop of the agent that came first leaves the
/// update for its restore.
pub async fn start_woken_turn(daemon: &impl Daemon, workspace: SpaceSelector) -> Result<bool> {
    let turn: WokenTurn = request(daemon, AgentMethod::StartWokenTurn { workspace }).await?;
    Ok(turn.starts)
}

/// Record the turn of `workspace`'s agent, running `session`, that
/// `failure` ended, with the reset its error states, as a hook `made` the
/// report.
pub async fn report_turn_failure(
    daemon: &impl Daemon,
    workspace: SpaceSelector,
    failed: FailedTurn,
    session: Option<AgentSessionId>,
    turn_end: TurnEnd,
    made: Option<std::time::SystemTime>,
) -> Result<AgentStatus> {
    let method = AgentMethod::ReportTurnFailure {
        workspace,
        failure: failed.failure,
        resets_at: failed.resets_at,
        session,
        execution: None,
        turn_end,
        made,
    };
    request(daemon, method).await
}

/// Record `change` to the subagents of `space`'s agent, as its hooks
/// report it.
pub async fn report_subagent(
    daemon: &impl Daemon,
    space: SpaceSelector,
    change: SubagentChange,
) -> Result<()> {
    request(daemon, AgentMethod::ReportSubagent { space, change }).await
}

/// Tell the daemon that the wake hook of `space`'s agent ended for `ended`
/// without starting the agent's turn.
pub async fn report_wake_end(
    daemon: &impl Daemon,
    space: SpaceSelector,
    ended: WakeEnd,
) -> Result<()> {
    request(daemon, AgentMethod::ReportWakeEnd { space, ended }).await
}

/// Wait until whether the agent of `workspace` is idle with undelivered
/// messages or queued item updates matches `due`. With `hooked`, the
/// execution whose agent a hook of its own wakes, it counts only while that
/// hook cannot wake it.
pub async fn await_wake(
    daemon: &impl Daemon,
    workspace: SpaceSelector,
    due: bool,
    hooked: Option<ExecutionId>,
) -> Result<()> {
    let method = AgentMethod::AwaitAgentWake {
        workspace,
        due,
        hooked,
    };
    let (_stream, body) = open(daemon, method).await?;
    body.into_result().map(drop)
}

/// Send `report`, one of the reports a wrapper makes about its agent and
/// its proxy; whatever the daemon answers but an error took it.
pub async fn report(daemon: &impl Daemon, report: AgentMethod) -> Result<()> {
    call(daemon, report).await.map(drop)
}

/// Record that the interrupt key typed into `execution` of `space` ended
/// its agent's turn.
pub fn interrupt_turn(space: SpaceSelector, execution: ExecutionId) -> Prepared<AgentStatus> {
    Prepared::new(AgentMethod::InterruptTurn { space, execution })
}

/// Tell the daemon that Shoal types into the terminal of `execution` of
/// `space` now, so the keys its agent reads next are not the user's.
pub async fn report_typing(
    daemon: &impl Daemon,
    space: SpaceSelector,
    execution: ExecutionId,
) -> Result<()> {
    let method = AgentMethod::ReportTyping {
        workspace: space,
        execution,
    };
    request(daemon, method).await
}

/// Tell the daemon that the caller attached to the sessions of `space`.
pub async fn report_attach(daemon: &impl Daemon, space: SpaceSelector) -> Result<()> {
    request(daemon, AgentMethod::ReportAttach { space }).await
}

/// The agents connected in the spaces the caller reaches.
pub async fn all(daemon: &impl Daemon) -> Result<Vec<RunningAgent>> {
    request(daemon, AgentMethod::ListAgents).await
}

pub fn restart(space: SpaceSelector, restart: AgentRestart) -> Prepared<RestartOutcome> {
    Prepared::new(AgentMethod::RestartAgent { space, restart })
}

/// Drop the restart the daemon recorded for the agent of `space`, returning
/// how it would have restarted, if anything was recorded.
pub fn cancel_restart(space: SpaceSelector) -> Prepared<Option<AgentRestart>> {
    Prepared::new(AgentMethod::CancelRestart { space })
}

pub fn resume(space: SpaceSelector, resume: AgentResume) -> Prepared<ResumeOutcome> {
    Prepared::new(AgentMethod::ResumeAgent { space, resume })
}

/// The agents connected in `space`, a workspace or a running chat.
pub async fn running(daemon: &impl Daemon, space: SpaceSelector) -> Result<Vec<RunningAgent>> {
    request(daemon, AgentMethod::SpaceAgents { space }).await
}

/// The caller's login for Git over HTTPS to `host`, or none.
pub async fn git_credential(daemon: &impl Daemon, host: String) -> Result<Option<GitCredential>> {
    request(daemon, AgentMethod::GitCredential { host }).await
}

/// The session of the agent in `space`, which a fork starts from.
pub fn session(space: SpaceSelector) -> Prepared<AgentSession> {
    Prepared::new(AgentMethod::AgentSession { space })
}
