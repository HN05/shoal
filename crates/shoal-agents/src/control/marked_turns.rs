use anyhow::{Context, Result};
use shoal_ids::execution_ids::ExecutionId;

use crate::Agents;
use crate::model::Space;

impl Agents {
    pub async fn agent_turn(
        &self,
        space: &Space,
        execution: Option<&ExecutionId>,
    ) -> Result<(ExecutionId, crate::agent::Agent)> {
        let refusal = || {
            format!(
                "only an agent Shoal runs in {} writes in its chat",
                space.name
            )
        };
        let execution = execution.with_context(refusal)?.to_owned();
        let agent = self
            .executions
            .with_agent(&execution, |agent| {
                (agent.workspace_id == space.id).then(|| agent.name.clone())
            })
            .await
            .flatten()
            .with_context(refusal)?;
        Ok((execution, agent))
    }
}
