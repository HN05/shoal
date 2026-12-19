use crate::space_names::SpaceSelector;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::agent_session_ids::AgentSessionId;
use shoal_ids::execution_ids::ExecutionId;

use super::{Forwarding, Lifetime, Target};

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AgentMethod {
    /// The caller's execution, when scoped, is recorded as the reporter,
    /// and `session` as the agent session it resumes. `turn_end` comes with
    /// an idle report that ends a turn.
    SetAgentState {
        workspace: SpaceSelector,
        state: crate::state::AgentState,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        session: Option<AgentSessionId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        turn_end: Option<TurnEnd>,
        /// When the hook made the report, which orders it among those that
        /// arrive late; when it arrives, without one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        made: Option<std::time::SystemTime>,
    },
    SetProgress {
        space: SpaceSelector,
        change: crate::progress::ProgressChange,
    },
    Progress {
        space: SpaceSelector,
    },
    Sleep {
        space: SpaceSelector,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sleep: Option<crate::state::Sleep>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        timer: Option<crate::sleep::WakeTimer>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        interrupt: bool,
    },
    /// [`Self::SetAgentState`] working for the turn a hook starts with the
    /// updates it delivers, a wake hook's or a prompt's, unless a stop of the
    /// caller's agent came first, which leaves the updates for its restore.
    /// Answers whether the turn starts.
    StartWokenTurn {
        workspace: SpaceSelector,
    },
    /// [`Self::SetAgentState`] idle for a turn `failure` ended, which may
    /// schedule a retry of the turn. An unscoped caller, such as the wrapper
    /// whose proxy ended the turn, names the reporting `execution`.
    ReportTurnFailure {
        workspace: SpaceSelector,
        failure: crate::state::TurnFailure,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        resets_at: Option<crate::time::UnixTime>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        session: Option<AgentSessionId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        execution: Option<ExecutionId>,
        #[serde(default, skip_serializing_if = "TurnEnd::is_empty")]
        turn_end: TurnEnd,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        made: Option<std::time::SystemTime>,
    },
    ReportSubagent {
        space: SpaceSelector,
        change: SubagentChange,
    },
    /// A request of a subagent of `execution`'s agent passed its proxy,
    /// which its wrapper reports, so a subagent whose stop was lost stops
    /// counting once its requests stop.
    ReportSubagentRequest {
        space: SpaceSelector,
        execution: ExecutionId,
    },
    ReportWakeEnd {
        space: SpaceSelector,
        ended: WakeEnd,
    },
    ReportProxyRetry {
        workspace: SpaceSelector,
        execution: ExecutionId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        retry: Option<crate::executions::ProxyRetry>,
    },
    /// The upstream of `execution`'s proxy refuses requests until Unix
    /// second `resets_at`, such as a usage limit's reset, which its wrapper
    /// reports so a retry of the agent's turn waits past it.
    ReportUpstreamReset {
        workspace: SpaceSelector,
        execution: ExecutionId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        resets_at: Option<crate::time::UnixTime>,
    },
    /// A limit the upstream of `execution`'s proxy is under, which its
    /// wrapper reports so queued agents that would meet it wait it out;
    /// `None` forgets every limit the proxy reported, once another proxy
    /// replaces it or none runs.
    ReportUpstreamLimit {
        workspace: SpaceSelector,
        execution: ExecutionId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        limit: Option<crate::executions::UpstreamLimit>,
    },
    ReportUpstreamAnswered {
        workspace: SpaceSelector,
        execution: ExecutionId,
        key: crate::executions::LimitKey,
    },
    /// The runtime of the CI job in `space` is about to create `created`,
    /// as the proxy that the job's wrapper serves its runner reports.
    ReportJobContainers {
        space: SpaceSelector,
        created: crate::containers::JobContainerCreates,
    },
    /// The agent `execution` runs read a key from its terminal at `at`, as
    /// its wrapper finds by the terminal's access time.
    ReportInput {
        workspace: SpaceSelector,
        execution: ExecutionId,
        at: crate::time::UnixTime,
    },
    /// Shoal types into the terminal of the agent `execution` runs now, so
    /// the keys it reads next are not the user's.
    ReportTyping {
        workspace: SpaceSelector,
        execution: ExecutionId,
    },
    ReportAttach {
        space: SpaceSelector,
    },
    /// Long-lived: answers once whether the workspace's agent is idle with
    /// undelivered messages or queued item updates matches `due`. With
    /// `hooked`, the execution whose agent a hook of its own wakes, it
    /// answers only while that hook cannot wake it.
    AwaitAgentWake {
        workspace: SpaceSelector,
        due: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        hooked: Option<ExecutionId>,
    },
    ListAgents,
    SpaceAgents {
        space: SpaceSelector,
    },
    /// Refuse, without acting, when the daemon of the space's machine
    /// cannot interrupt every running turn of the space.
    CheckInterrupt {
        space: SpaceSelector,
    },
    /// Cancel every running turn of the space: the daemon of its machine
    /// types each agent's interrupt key into its place and records it idle.
    /// With `expected`, only while the agent is in that turn and works for
    /// that thread, else it refuses and leaves the agent running.
    InterruptTurns {
        space: SpaceSelector,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        expected: Option<ExpectedTurn>,
    },
    /// Restart the space's agent; with `agent`, only an agent of that name.
    RestartAgent {
        space: SpaceSelector,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        agent: Option<crate::agent::Agent>,
        restart: crate::model::AgentRestart,
    },
    CancelRestart {
        space: SpaceSelector,
    },
    ResumeAgent {
        space: SpaceSelector,
        resume: crate::model::AgentResume,
    },
    AgentSession {
        space: SpaceSelector,
    },
    /// The unread alerts and queued item updates of a space, without
    /// waiting or polling the forge. It replaces a running watch. Acknowledge
    /// them with [`Self::AcknowledgePrUpdates`].
    AgentUpdates {
        space: SpaceSelector,
    },
    /// Long-lived: what [`Self::AgentUpdates`] answers, once there is any.
    WaitAgentUpdates {
        space: SpaceSelector,
    },
    UpdatesWaiting {
        space: SpaceSelector,
    },
    /// The caller's login for Git over HTTPS to `host`: the agent token
    /// `[machine.forges]` sets for it. An unscoped caller gets none.
    GitCredential {
        host: String,
    },
    AcknowledgePrUpdates {
        space: SpaceSelector,
        deliveries: Vec<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        messages: Vec<crate::alerts::MarkedAlert>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        leftovers: Vec<u32>,
    },
}

/// The turn an interrupt is for, as the space's agent record showed it:
/// the turn the agent was in and the thread it worked for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ExpectedTurn {
    pub thread: crate::threads::ThreadNumber,
    pub turn: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WaitingUpdates {
    pub waiting: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WokenTurn {
    pub starts: bool,
}

/// Why a hook or wrapper ended a wake attempt without starting a turn.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum WakeEnd {
    Failed {
        error: String,
    },
    AgentExited,
    /// The agent's process could not be inspected, which counts as exited.
    AgentUnknown,
    Stopped,
    Signalled {
        signal: String,
    },
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TurnEnd {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt_cache_secs: Option<u64>,
    /// The turn's final message, which is the question when the agent
    /// marked the turn as asking the user in its chat.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub final_message: Option<String>,
    /// Whether an interrupt ended the turn, such as the user's interrupt
    /// key, rather than the agent finishing it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub interrupted: bool,
}

impl TurnEnd {
    fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SubagentChange {
    Started {
        agent_id: String,
    },
    Stopped {
        agent_id: String,
    },
    /// Its session started, resumed or cleared, which leaves none of the
    /// subagents from before running.
    SessionStarted,
}

impl AgentMethod {
    pub fn lifetime(&self) -> Lifetime {
        match self {
            Self::AwaitAgentWake { .. } | Self::WaitAgentUpdates { .. } => Lifetime::Resumed,
            // A restart waits for requests of the wrapper it restores.
            Self::RestartAgent { .. } => Lifetime::Open,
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
            | Self::ReportJobContainers { .. }
            | Self::ReportInput { .. }
            | Self::ReportTyping { .. }
            | Self::ReportAttach { .. }
            | Self::ListAgents
            | Self::SpaceAgents { .. }
            | Self::CheckInterrupt { .. }
            | Self::InterruptTurns { .. }
            | Self::CancelRestart { .. }
            | Self::ResumeAgent { .. }
            | Self::AgentSession { .. }
            | Self::AgentUpdates { .. }
            | Self::UpdatesWaiting { .. }
            | Self::GitCredential { .. }
            | Self::AcknowledgePrUpdates { .. } => Lifetime::Reply,
        }
    }
}

impl AgentMethod {
    pub(super) fn reads_only(&self) -> bool {
        match self {
            Self::AgentUpdates { .. }
            | Self::UpdatesWaiting { .. }
            | Self::Progress { .. }
            | Self::GitCredential { .. }
            | Self::ListAgents => true,
            Self::SetAgentState { .. }
            | Self::SetProgress { .. }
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
            | Self::ReportJobContainers { .. }
            | Self::ReportInput { .. }
            | Self::ReportTyping { .. }
            | Self::ReportAttach { .. }
            | Self::AwaitAgentWake { .. }
            | Self::SpaceAgents { .. }
            | Self::CheckInterrupt { .. }
            | Self::InterruptTurns { .. }
            | Self::RestartAgent { .. }
            | Self::CancelRestart { .. }
            | Self::ResumeAgent { .. }
            | Self::AgentSession { .. }
            | Self::WaitAgentUpdates { .. }
            | Self::AcknowledgePrUpdates { .. } => false,
        }
    }

    pub(super) fn repeatable(&self) -> bool {
        match self {
            Self::AgentUpdates { .. }
            | Self::UpdatesWaiting { .. }
            | Self::Progress { .. }
            | Self::GitCredential { .. }
            | Self::ListAgents
            | Self::AwaitAgentWake { .. }
            | Self::SpaceAgents { .. }
            | Self::CheckInterrupt { .. }
            | Self::AgentSession { .. }
            | Self::WaitAgentUpdates { .. } => true,
            Self::SetAgentState { .. }
            | Self::SetProgress { .. }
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
            | Self::ReportJobContainers { .. }
            | Self::ReportInput { .. }
            | Self::ReportTyping { .. }
            | Self::ReportAttach { .. }
            | Self::InterruptTurns { .. }
            | Self::RestartAgent { .. }
            | Self::CancelRestart { .. }
            | Self::ResumeAgent { .. }
            | Self::AcknowledgePrUpdates { .. } => false,
        }
    }
}

impl AgentMethod {
    /// An agent's hooks and wrapper report to the machine the agent runs
    /// on, so their requests stay there.
    pub fn forwarding(&self) -> Forwarding {
        match self {
            Self::SetProgress { .. }
            | Self::Progress { .. }
            | Self::Sleep { .. }
            | Self::SpaceAgents { .. }
            | Self::CheckInterrupt { .. }
            | Self::InterruptTurns { .. }
            | Self::RestartAgent { .. }
            | Self::CancelRestart { .. }
            | Self::ResumeAgent { .. } => Forwarding::Online,
            // A fork starts from the session files where the caller runs;
            // the list is of this machine's agents.
            Self::AgentSession { .. }
            | Self::ListAgents
            | Self::SetAgentState { .. }
            | Self::StartWokenTurn { .. }
            | Self::ReportTurnFailure { .. }
            | Self::ReportSubagent { .. }
            | Self::ReportSubagentRequest { .. }
            | Self::ReportWakeEnd { .. }
            | Self::ReportProxyRetry { .. }
            | Self::ReportUpstreamReset { .. }
            | Self::ReportUpstreamLimit { .. }
            | Self::ReportUpstreamAnswered { .. }
            | Self::ReportJobContainers { .. }
            | Self::ReportInput { .. }
            | Self::ReportTyping { .. }
            | Self::ReportAttach { .. }
            | Self::AwaitAgentWake { .. }
            | Self::AgentUpdates { .. }
            | Self::WaitAgentUpdates { .. }
            | Self::UpdatesWaiting { .. }
            | Self::GitCredential { .. }
            | Self::AcknowledgePrUpdates { .. } => Forwarding::Never,
        }
    }

    pub fn target(&self) -> Option<Target<'_>> {
        match self {
            Self::SetAgentState { workspace, .. }
            | Self::StartWokenTurn { workspace }
            | Self::ReportTurnFailure { workspace, .. }
            | Self::ReportProxyRetry { workspace, .. }
            | Self::ReportUpstreamReset { workspace, .. }
            | Self::ReportUpstreamLimit { workspace, .. }
            | Self::ReportUpstreamAnswered { workspace, .. }
            | Self::ReportJobContainers {
                space: workspace, ..
            }
            | Self::ReportInput { workspace, .. }
            | Self::ReportTyping { workspace, .. }
            | Self::AwaitAgentWake { workspace, .. } => Some(Target::Space(workspace)),
            Self::SetProgress { space, .. }
            | Self::Progress { space }
            | Self::Sleep { space, .. }
            | Self::ReportSubagent { space, .. }
            | Self::ReportSubagentRequest { space, .. }
            | Self::ReportWakeEnd { space, .. }
            | Self::ReportAttach { space }
            | Self::SpaceAgents { space }
            | Self::CheckInterrupt { space }
            | Self::InterruptTurns { space, .. }
            | Self::RestartAgent { space, .. }
            | Self::CancelRestart { space }
            | Self::ResumeAgent { space, .. }
            | Self::AgentSession { space }
            | Self::AgentUpdates { space }
            | Self::WaitAgentUpdates { space }
            | Self::UpdatesWaiting { space }
            | Self::AcknowledgePrUpdates { space, .. } => Some(Target::Space(space)),
            Self::GitCredential { .. } | Self::ListAgents => None,
        }
    }
}
