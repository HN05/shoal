use anyhow::Result;
use shoal_ids::execution_ids::ExecutionId;
use shoal_protocol::space_names::SpaceSelector;
use std::time::Duration;

use crate::Agents;
use crate::daemon::Daemon;
use crate::time::UnixTime;

/// The access time a report gives is the second the read moved it to, which
/// follows the typing at once. A read of Shoal's keys that left it unchanged
/// reports nothing, so a later key is the user's.
const TYPED_FOR: Duration = Duration::from_secs(2);

impl Agents {
    /// The first read reported after Shoal started typing is Shoal's when it
    /// came within [`TYPED_FOR`]. Every other read is the user's interaction.
    pub async fn report_input(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        execution: &ExecutionId,
        at: UnixTime,
    ) -> Result<()> {
        let space = daemon.spaces().space(selector).await?;
        let shoals = (self.executions)
            .with_agent(execution, |agent| {
                (agent.workspace_id == space.id).then(|| {
                    let typed = agent.typed_at.take();
                    typed.is_some_and(|typed| (typed..=typed + TYPED_FOR).contains(&at))
                })
            })
            .await
            .flatten();
        match shoals {
            Some(false) => self.record_interaction(&space.id, at).await,
            Some(true) | None => Ok(()),
        }
    }

    pub async fn report_typing(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        execution: &ExecutionId,
    ) -> Result<()> {
        let space = daemon.spaces().space(selector).await?;
        (self.executions)
            .with_agent(execution, |agent| {
                if agent.workspace_id == space.id {
                    agent.typed_at = Some(UnixTime::now());
                }
            })
            .await;
        Ok(())
    }
}

#[cfg(test)]
mod tests;
