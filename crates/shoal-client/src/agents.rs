use anyhow::Result;
use shoal_protocol::agents::GitCredential;

use shoal_ids::execution_ids::ExecutionId;

use crate::connection::{Daemon, Prepared, await_reply, call, request};
use shoal_ids::agent_session_ids::AgentSessionId;
use shoal_protocol::space_names::SpaceSelector;
use shoal_protocol::{
    agent::Agent,
    executions::FailedTurn,
    model::{
        AgentRestart, AgentResume, AgentSession, AgentStatus, InterruptedTurns, RestartOutcome,
        ResumeOutcome, RunningAgent,
    },
    protocol::{AgentMethod, ExpectedTurn, SubagentChange, TurnEnd, WakeEnd, WokenTurn},
    state::AgentState,
};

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

/// Whether the turn starts: a stop of the agent that came first leaves the
/// update for its restore.
pub async fn start_woken_turn(daemon: &impl Daemon, workspace: SpaceSelector) -> Result<bool> {
    let turn: WokenTurn = request(daemon, AgentMethod::StartWokenTurn { workspace }).await?;
    Ok(turn.starts)
}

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

pub async fn report_subagent(
    daemon: &impl Daemon,
    space: SpaceSelector,
    change: SubagentChange,
) -> Result<()> {
    request(daemon, AgentMethod::ReportSubagent { space, change }).await
}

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
/// hook cannot wake it. The wait goes on across daemon restarts, and may
/// itself begin after one, before the wrapper reattached.
pub async fn await_wake(
    daemon: &impl Daemon,
    workspace: SpaceSelector,
    due: bool,
    hooked: Option<ExecutionId>,
) -> Result<()> {
    let method = || AgentMethod::AwaitAgentWake {
        workspace: workspace.clone(),
        due,
        hooked: hooked.clone(),
    };
    await_reply(daemon, method, true).await.map(drop)
}

pub async fn report(daemon: &impl Daemon, report: AgentMethod) -> Result<()> {
    call(daemon, report).await.map(drop)
}

pub fn check_interrupt(space: SpaceSelector) -> Prepared<()> {
    Prepared::new(AgentMethod::CheckInterrupt { space })
}

/// Interrupt the running turns of the space `space`; with `expected`, only
/// while its agent runs that turn for that thread.
pub fn interrupt_turns(
    space: SpaceSelector,
    expected: Option<ExpectedTurn>,
) -> Prepared<InterruptedTurns> {
    Prepared::new(AgentMethod::InterruptTurns { space, expected })
}

pub async fn report_attach(daemon: &impl Daemon, space: SpaceSelector) -> Result<()> {
    request(daemon, AgentMethod::ReportAttach { space }).await
}

pub async fn all(daemon: &impl Daemon) -> Result<Vec<RunningAgent>> {
    request(daemon, AgentMethod::ListAgents).await
}

pub fn restart(
    space: SpaceSelector,
    agent: Option<Agent>,
    restart: AgentRestart,
) -> Prepared<RestartOutcome> {
    Prepared::new(AgentMethod::RestartAgent {
        space,
        agent,
        restart,
    })
}

pub fn cancel_restart(space: SpaceSelector) -> Prepared<Option<AgentRestart>> {
    Prepared::new(AgentMethod::CancelRestart { space })
}

pub fn resume(space: SpaceSelector, resume: AgentResume) -> Prepared<ResumeOutcome> {
    Prepared::new(AgentMethod::ResumeAgent { space, resume })
}

pub async fn running(daemon: &impl Daemon, space: SpaceSelector) -> Result<Vec<RunningAgent>> {
    request(daemon, AgentMethod::SpaceAgents { space }).await
}

pub async fn git_credential(daemon: &impl Daemon, host: String) -> Result<Option<GitCredential>> {
    request(daemon, AgentMethod::GitCredential { host }).await
}

pub fn session(space: SpaceSelector) -> Prepared<AgentSession> {
    Prepared::new(AgentMethod::AgentSession { space })
}
