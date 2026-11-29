//! The agents requests come from: those a test runs.
use anyhow::{Context as _, Result};
use futures_util::future::BoxFuture;
use shoal_ids::execution_ids::ExecutionId;
use shoal_protocol::agent::Agent;
use shoal_protocol::model::Space;

use crate::daemon::{CallerAgent, Callers};
use crate::scope::Caller;
use crate::stand_in::Recorded;

/// The agents a test runs, which its callers come from.
impl Callers for Recorded {
    fn agent_turn<'a>(
        &'a self,
        space: &'a Space,
        execution: Option<&'a ExecutionId>,
    ) -> BoxFuture<'a, Result<(ExecutionId, Agent)>> {
        let refusal = || {
            format!(
                "only an agent Shoal runs in {} writes in its chat",
                space.name
            )
        };
        let ran = execution.and_then(|execution| self.agents.ran(execution));
        let turn = (execution.zip(ran))
            .filter(|(_, ran)| ran.space == space.id)
            .map(|(execution, ran)| (execution.clone(), ran.agent))
            .with_context(refusal);
        Box::pin(async { turn })
    }

    fn caller_agent<'a>(&'a self, caller: &'a Caller) -> BoxFuture<'a, Option<CallerAgent>> {
        Box::pin(async {
            let execution = caller.execution_id()?;
            let ran = self.agents.ran(execution)?;
            Some(CallerAgent {
                execution: execution.clone(),
                name: ran.agent,
                space_id: ran.space,
            })
        })
    }
}
