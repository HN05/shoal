use schemars::JsonSchema;
use serde::Deserialize;
use shoal_client::{agents, connection::Daemon};
use shoal_protocol::{
    item_numbers::ItemNumber,
    model::{InterruptedTurns, RunningAgent},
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
    const ERRORS: &'static [ErrorCode] = &[ErrorCode::NotFound, ErrorCode::ScopeDenied];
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
