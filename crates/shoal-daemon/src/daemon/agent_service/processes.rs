//! The processes of spaces that Shoal does not track as executions.
use crate::daemon::Manager;
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_agents::daemon::Processes;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::recovery::ReconcileOptions;
use shoal_protocol::space_names::SpaceSelector;

impl Processes for Manager {
    fn stop_untracked_processes<'a>(
        &'a self,
        selector: &'a SpaceSelector,
        requester: Option<u32>,
    ) -> BoxFuture<'a, Result<usize>> {
        Box::pin(async move {
            let selection = shoal_protocol::processes::Selection::Processes;
            let stopped = self
                .spaces
                .stop_space_processes(self, selector, selection, requester);
            Ok(stopped.await?.processes)
        })
    }

    fn acknowledge_leftovers<'a>(
        &'a self,
        selector: &'a SpaceSelector,
        pids: &'a [u32],
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.spaces.acknowledge_leftovers(selector, pids))
    }

    fn prove_execution_ended<'a>(
        &'a self,
        id: &'a SpaceId,
        execution: &'a ExecutionId,
    ) -> BoxFuture<'a, Result<bool>> {
        Box::pin(async move {
            let options = ReconcileOptions {
                repair: true,
                // A protection handoff is persisted only after Shoal has
                // decided to stop the agent, and its pause clears the child
                // identity before the daemon can restart, so the launch
                // proof is unavailable even though the process scan proves
                // that no survivor is visible.
                acknowledge_stopped: true,
                ..Default::default()
            };
            let report = (self.spaces)
                .reconcile(self, &SpaceSelector::id(id), options)
                .await?;
            Ok((report.executions.iter()).any(|ended| ended.id == *execution && ended.cleared))
        })
    }
}
