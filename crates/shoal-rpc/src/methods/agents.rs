use schemars::JsonSchema;
use serde::Deserialize;
use shoal_client::{agents, connection::Daemon};
use shoal_protocol::model::RunningAgent;

use crate::{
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
