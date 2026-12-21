use std::{collections::BTreeMap, sync::Arc};

use anyhow::{Context, Result};
use shoal_daemon_base::claims::{Claim, ClaimKind, Wanted};
use shoal_daemon_base::operations::supervision::RecordedStep;
use shoal_protocol::protocol::operations::merge::{MergeAction, MergeEvent};
use shoal_store::operations::OperationId;

use super::operation::{self, Merging, Reply, Reported};
use super::owner::MergeOwner;
use super::record::{MergeRecord, PlannedMerge};
use crate::{
    Spaces,
    daemon::Daemon,
    log,
    model::{MergeOptions, MergePlan, Workspace},
    scope::Caller,
};

impl Spaces {
    pub(crate) async fn start_merge(
        &self,
        daemon: &Arc<dyn Daemon>,
        workspace: &Workspace,
        options: MergeOptions,
        env: Option<BTreeMap<String, String>>,
        caller: &Caller,
    ) -> Result<String> {
        let record = MergeRecord::begun(options, caller);
        let id = workspace.id.clone();
        let claimed = (self.claims)
            .try_take_recorded(step_claim(), move |tx, claim| {
                operation::begin(tx, &id, record, claim).map(Some)
            })
            .await?;
        let (claim, merging) = claimed.context("the new merge was not claimed")?;
        let id = merging.id;
        let started = (self.start_merge_worker(daemon, merging, claim, env, caller)).await;
        if started.is_err() {
            self.forget_merge(id).await;
        }
        started
    }

    /// The operation replaces a worker it loses until the merge ends, which
    /// releases the claim. A worker that does not start releases the claim,
    /// which leaves the merge to the next restart.
    pub(super) async fn start_merge_worker(
        &self,
        daemon: &Arc<dyn Daemon>,
        merging: Merging,
        claim: Claim,
        env: Option<BTreeMap<String, String>>,
        caller: &Caller,
    ) -> Result<String> {
        let Merging {
            id,
            workspace,
            record,
            ..
        } = merging;
        let owner = Arc::new(MergeOwner {
            daemon: daemon.clone(),
            id,
            workspace: workspace.clone(),
        });
        let options = record.merge.clone();
        let recording = (self.operations).record_merge(workspace, options, id, claim, caller);
        recording.await?.start_supervised(env, owner).await
    }

    async fn forget_merge(&self, id: OperationId) {
        let forgetting = (self.store).write(move |tx| {
            operation::forget(tx, id);
            Ok(())
        });
        if let Err(error) = forgetting.await {
            log!("merge {id} not forgotten: {error:#}");
        }
    }

    /// A failed step is decided on what the repository shows of it.
    pub async fn step_merge(
        &self,
        daemon: &dyn Daemon,
        worker: String,
        event: MergeEvent,
    ) -> Result<MergeAction> {
        let facts = match event {
            MergeEvent::Failed { .. } => {
                let merging = operation::of_worker(&self.store.state(), &worker)?;
                self.merge_facts_or_unknown(&merging).await
            }
            MergeEvent::Begun | MergeEvent::Merged { .. } | MergeEvent::Pushed => {
                Default::default()
            }
        };
        let reported = (self.store).write(move |tx| operation::report(tx, &worker, &event, &facts));
        let Reported {
            binding,
            workspace,
            reply,
        } = reported.await?;
        match reply {
            Reply::Step { action, advanced } => {
                if advanced {
                    (self.operations).recorded_step(&binding, RecordedStep::Advanced)?;
                }
                Ok(action)
            }
            Reply::Ended { record, ending } => {
                let ended = self.end_merge(daemon, &workspace, &record, ending).await;
                (self.operations).recorded_step(&binding, RecordedStep::Finished(ended))?;
                Ok(MergeAction::End)
            }
        }
    }

    pub async fn record_merge_plan(&self, worker: &str, plan: &MergePlan) -> Result<()> {
        let (worker, planned) = (worker.to_owned(), PlannedMerge::of(plan));
        let workspace = plan.workspace.id.clone();
        (self.store)
            .write(move |tx| operation::plan(tx, &worker, &workspace, &planned))
            .await
    }

    pub async fn cancel_merge(&self, operation: &str) -> Result<Option<bool>> {
        let operation = operation.to_owned();
        (self.store)
            .write(move |tx| operation::cancel(tx, &operation))
            .await
    }
}

/// Each merge takes a claim of its own for its steps, so that merges hold no
/// claim against each other.
pub(super) fn step_claim() -> Wanted {
    let subject = format!("merge:{}", uuid::Uuid::new_v4());
    Wanted::exclusive(ClaimKind::OperationStep, [subject])
}

#[cfg(test)]
mod tests;
