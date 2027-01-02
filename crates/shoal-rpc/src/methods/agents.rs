//! The agents that run in spaces: listing them, interrupting a turn, and
//! restarting or resuming a space's agent.
use schemars::JsonSchema;
use serde::Deserialize;
use shoal_client::{agents, connection::Daemon};
use shoal_ids::execution_ids::ExecutionId;
use shoal_protocol::{
    agent::Agent,
    config::permissions::PermissionChange,
    item_numbers::ItemNumber,
    model::{
        AgentRestart, AgentResume, AgentSession, InterruptedTurns, RestartAnswer, ResumeOutcome,
        RunningAgent,
    },
    protocol::{ErrorCode, ExpectedTurn},
    space_names::SpaceSelector,
    threads::ThreadNumber,
};

use crate::{
    current,
    declaration::{Declaration, Effect, Method},
    session::Context,
};

/// List the agents running on this machine in the spaces the caller reads,
/// with the turn state each reported last.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct List {}

impl Declaration for List {
    const NAME: &'static str = "shoal/agents/list";
    const CLIENT: Option<&'static str> = Some("shoal_client::agents::all");
    const EFFECT: Effect = Effect::Read;
    type Result = Vec<RunningAgent>;
}

impl Method for List {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Vec<RunningAgent>> {
        agents::all(&context.daemon).await
    }
}

/// Cancel the running turn of a space's agent, which keeps running and
/// waits for its next prompt. With `expected`, only while the agent still
/// runs that turn for that thread; otherwise fail with `not_found` and leave
/// the agent running. Stopping the agent and cancelling a request are other
/// operations.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Interrupt {
    /// The space, such as `s12`.
    pub space: SpaceSelector,
    /// The turn and thread the space's agent record showed.
    #[serde(default)]
    pub expected: Option<Expected>,
}

/// The turn an interrupt is for, as the space's agent record gave it.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Expected {
    /// The record's `thread`, the thread the agent worked for.
    pub thread: ItemNumber,
    /// The record's `turn`, the turn the agent was in.
    pub turn: i64,
}

impl Declaration for Interrupt {
    const NAME: &'static str = "shoal/agents/interrupt";
    const CLIENT: Option<&'static str> = Some("shoal_client::agents::interrupt_turns");
    const EFFECT: Effect = Effect::Write;
    const TARGET: Option<&'static str> = Some("space");
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = InterruptedTurns;
}

impl Method for Interrupt {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<InterruptedTurns> {
        let expected = (self.expected).map(|expected| ExpectedTurn {
            thread: ThreadNumber::Full(expected.thread),
            turn: expected.turn,
        });
        let space = current::space(context, self.space).await?;
        agents::interrupt_turns(space, expected)
            .send(&context.daemon)
            .await
    }
}

const ERRORS: &[ErrorCode] = &[ErrorCode::NotFound, ErrorCode::ScopeDenied];

/// The agents running in the space `space`, else the caller's own.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Running {
    #[serde(default)]
    pub space: Option<SpaceSelector>,
}

impl Declaration for Running {
    const NAME: &'static str = "shoal/agents/running";
    const CLIENT: Option<&'static str> = Some("shoal_client::agents::running");
    const EFFECT: Effect = Effect::Read;
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = Vec<RunningAgent>;
}

impl Method for Running {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Vec<RunningAgent>> {
        let space = current::own_space(context, self.space).await?;
        agents::running(&context.daemon, space).await
    }
}

/// The agent of the space `space`, else the caller's own, with the session
/// a fork of it starts from: the caller's own agent there, else the space's
/// only one. It refuses with `not_found` while no agent runs there and with
/// `not_ready` until the agent reports its session.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Session {
    #[serde(default)]
    pub space: Option<SpaceSelector>,
}

impl Declaration for Session {
    const NAME: &'static str = "shoal/agents/session";
    const CLIENT: Option<&'static str> = Some("shoal_client::agents::session");
    const EFFECT: Effect = Effect::Read;
    const ERRORS: &'static [ErrorCode] = &[
        ErrorCode::NotFound,
        ErrorCode::ScopeDenied,
        ErrorCode::NotReady,
    ];
    type Result = AgentSession;
}

impl Method for Session {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<AgentSession> {
        let space = current::own_space(context, self.space).await?;
        agents::session(space).send(&context.daemon).await
    }
}

/// Restart the agent running in the space `space`, else the caller's own,
/// resuming its session with the agent's current binary; with `agent`, only
/// while that agent runs there. An agent in a turn restarts once it ends,
/// which the daemon keeps so the call returns at once; `now` interrupts the
/// turn instead. With `fresh`, the agent starts a new session without the
/// conversation so far; `prompt` is its next task, in place of continuing an
/// interrupted turn; with `sequential`, one at a time with the other
/// sequential restarts; with `in_place`, in the terminal it runs in.
/// `permissions` changes the permissions it was given, within those the
/// caller holds. A newer restart of the space replaces the pending one, whose
/// options the answer names as `superseded`, keeping its permissions unless it
/// changes them again.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Restart {
    #[serde(default)]
    pub space: Option<SpaceSelector>,
    #[serde(default)]
    pub agent: Option<Agent>,
    #[serde(default)]
    pub now: bool,
    #[serde(default)]
    pub fresh: bool,
    #[serde(default)]
    pub prompt: Option<String>,
    #[serde(default)]
    pub sequential: bool,
    #[serde(default)]
    pub in_place: bool,
    #[serde(default)]
    pub permissions: Option<PermissionChange>,
}

impl Declaration for Restart {
    const NAME: &'static str = "shoal/agents/restart";
    const CLIENT: Option<&'static str> = Some("shoal_client::agents::restart");
    const EFFECT: Effect = Effect::Write;
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = RestartAnswer;
}

impl Method for Restart {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<RestartAnswer> {
        let space = current::own_space(context, self.space).await?;
        let restart = AgentRestart {
            now: self.now,
            fresh: self.fresh,
            prompt: self.prompt,
            in_place: self.in_place,
            sequential: self.sequential,
            change: self.permissions,
        };
        agents::restart(space, self.agent, restart)
            .send(&context.daemon)
            .await
    }
}

/// Cancel the restart that waits for the turn of the agent in the space
/// `space`, else the caller's own, to end; the restart it cancelled, if
/// one waited.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CancelRestart {
    #[serde(default)]
    pub space: Option<SpaceSelector>,
}

impl Declaration for CancelRestart {
    const NAME: &'static str = "shoal/agents/cancel_restart";
    const CLIENT: Option<&'static str> = Some("shoal_client::agents::cancel_restart");
    const EFFECT: Effect = Effect::Write;
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = Option<AgentRestart>;
}

impl Method for CancelRestart {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Option<AgentRestart>> {
        let space = current::own_space(context, self.space).await?;
        agents::cancel_restart(space).send(&context.daemon).await
    }
}

/// Resume what the space `space`, else the caller's own, saved when it
/// stopped: its agent's session and its stopped commands, or only the
/// executions `executions` names. It waits in the agent queue for a slot
/// unless `now`; a named space's last session continues at once.
/// `permissions` changes the permissions its agent was given, within those
/// the caller holds.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Resume {
    #[serde(default)]
    pub space: Option<SpaceSelector>,
    #[serde(default)]
    pub executions: Vec<ExecutionId>,
    #[serde(default)]
    pub now: bool,
    #[serde(default)]
    pub permissions: Option<PermissionChange>,
}

impl Declaration for Resume {
    const NAME: &'static str = "shoal/agents/resume";
    const CLIENT: Option<&'static str> = Some("shoal_client::agents::resume");
    const EFFECT: Effect = Effect::Write;
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = ResumeOutcome;
}

impl Method for Resume {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<ResumeOutcome> {
        let alone = self.space.is_some();
        let space = current::own_space(context, self.space).await?;
        let resume = AgentResume {
            executions: self.executions.into_iter().collect(),
            now: self.now,
            alone,
            change: self.permissions,
            ..AgentResume::default()
        };
        agents::resume(space, resume).send(&context.daemon).await
    }
}
