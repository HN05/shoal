use std::{collections::BTreeMap, sync::Arc};

use anyhow::{Context, Result};
use shoal_daemon_base::claims::{Claim, ClaimKind, Wanted};
use shoal_daemon_base::operations::supervision::{RecordedStep, worker_id};
use shoal_ids::space_ids::SpaceId;
use shoal_ids::worktree_ids::WorktreeId;
use shoal_protocol::protocol::operations::preparation::{PreparationAction, PreparationEvent};
use shoal_protocol::protocol::operations::{Ended, Failure, Outcome, Preparation, Prepared};
use shoal_protocol::space_names::SpaceSelector;
use shoal_store::operations::OperationId;

use super::decide::Ending;
use super::operation::{self, Asked, Preparing, Reply, Reported};
use super::owner::PreparationOwner;
use super::record::PreparationRecord;
use crate::starts::waiting::records::StoredSteps;
use crate::{
    Spaces,
    daemon::Daemon,
    log,
    model::{QueueEntry, Space, Workspace},
    scope::Caller,
};

impl Spaces {
    /// Record the preparation of the workspace `workspace`, or of the
    /// worktree `worktree` its space writes, that takes `steps`, and start
    /// its worker, which acts as `caller` in `env`.
    /// Returns the ID of the operation callers follow, whichever worker
    /// carries the preparation out. A request that a preparation under way
    /// covers follows that preparation's operation, as the request a revert
    /// repeats after a restart follows the preparation the daemon resumed.
    /// One that a restart cut off goes on in the scope and environment it
    /// recorded, whoever's request takes it over.
    pub(crate) async fn start_preparation(
        &self,
        daemon: &Arc<dyn Daemon>,
        (workspace, worktree): (&Workspace, Option<WorktreeId>),
        steps: Preparation,
        env: Option<BTreeMap<String, String>>,
        caller: &Caller,
    ) -> Result<String> {
        let steps = StoredSteps::from(steps);
        let asker = caller.kind();
        let asked = Asked {
            steps: &steps,
            asker,
            worktree: worktree.as_ref(),
        };
        let state = self.store.state();
        if let Some(operation) = operation::covering_operation(&state, &workspace.id, asked)? {
            return Ok(operation);
        }
        let record = PreparationRecord {
            steps,
            worktree,
            env,
            scope_space_id: caller.space_id.clone().unless_root(),
            vouched: caller.vouched.as_deref().cloned(),
            worker: None,
            failure: None,
            cancelled: false,
            resumed: false,
        };
        let space = Space::from(workspace.clone());
        let agent_taken = agent_taken(&**daemon, &space).await;
        let id = workspace.id.clone();
        let claimed = (self.claims)
            .try_take_recorded(step_claim(), move |tx, claim| {
                operation::begin(tx, &id, record, (asker, agent_taken), claim).map(Some)
            })
            .await?;
        let (claim, preparing) = claimed.context("the new preparation was not claimed")?;
        let caller = preparing.record.worker_caller(caller);
        (self.start_preparation_worker(daemon, preparing, claim, &caller)).await
    }

    /// Whether a preparation of `workspace` is recorded, running or cut
    /// off by a restart.
    pub(crate) fn preparation_recorded(&self, workspace: &SpaceId) -> bool {
        match operation::of_workspace(&self.store.state(), workspace) {
            Ok(recorded) => !recorded.is_empty(),
            Err(error) => {
                log!("the preparation of {workspace} not read: {error:#}");
                false
            }
        }
    }

    /// Whether the agent queue holds an agent of the workspace `workspace`
    /// and so refuses it another. A space that is gone has none.
    pub(super) async fn workspace_agent_taken(
        &self,
        daemon: &dyn Daemon,
        workspace: &SpaceId,
    ) -> bool {
        match self.space_by_id(workspace).await {
            Ok(space) => agent_taken(daemon, &space).await,
            Err(_) => false,
        }
    }

    /// Start the first worker of `preparing`, which this run holds `claim`
    /// for, acting as `caller`, and return the ID of its operation. The
    /// operation replaces a worker it loses until the preparation ends,
    /// which releases the claim. A worker that does not start forgets the
    /// preparation, so the workspace takes its next one.
    pub(super) async fn start_preparation_worker(
        &self,
        daemon: &Arc<dyn Daemon>,
        preparing: Preparing,
        claim: Claim,
        caller: &Caller,
    ) -> Result<String> {
        let Preparing {
            id,
            workspace,
            record,
            ..
        } = preparing;
        let owner = Arc::new(PreparationOwner {
            daemon: daemon.clone(),
            id,
            workspace: workspace.clone(),
            worktree: record.worktree.clone(),
        });
        let started = async {
            let steps = record.steps.into();
            let prepared = (workspace, record.worktree);
            let recording =
                (self.operations).record_preparation(prepared, steps, id, claim, caller);
            recording.await?.start_supervised(record.env, owner).await
        };
        let started = started.await;
        if started.is_err() {
            self.forget_preparation(id).await;
        }
        started
    }

    /// Forget the preparation `id`, whose worker never started.
    async fn forget_preparation(&self, id: OperationId) {
        let forgetting = (self.store).write(move |tx| {
            operation::forget(tx, id);
            Ok(())
        });
        if let Err(error) = forgetting.await {
            log!("preparation {id} not forgotten: {error:#}");
        }
    }

    /// Record what `event`, from the worker `worker`, says of its
    /// preparation's last step, and return the step it takes next. Refuses
    /// a worker that a replacement took over from.
    pub async fn step_preparation(
        &self,
        worker: String,
        event: PreparationEvent,
    ) -> Result<PreparationAction> {
        let reported = (self.store).write(move |tx| {
            let reported = operation::report(tx, &worker, &event)?;
            Ok((reported, event))
        });
        let (reported, event) = reported.await?;
        let Reported {
            binding,
            workspace,
            worktree,
            reply,
        } = reported;
        match reply {
            Reply::Step { action, advanced } => {
                if advanced {
                    (self.operations).recorded_step(&binding, RecordedStep::Advanced)?;
                }
                Ok(action)
            }
            Reply::Ended(ending) => {
                let queued = match event {
                    PreparationEvent::Done { agent, .. } => agent.map(|agent| *agent),
                    PreparationEvent::Begun | PreparationEvent::Failed { .. } => None,
                };
                let prepared = (&workspace, worktree.as_ref());
                let ended = (self.end_preparation(prepared, &binding.worker, ending, queued)).await;
                (self.operations).recorded_step(&binding, RecordedStep::Finished(ended))?;
                Ok(PreparationAction::End)
            }
        }
    }

    /// How the operation of the worker `worker` ends once the preparation
    /// of `workspace`, or of the worktree its space writes, ended with
    /// `ending`, having `queued` its agent. The conversion that waits for
    /// the preparation reads the end first.
    pub(super) async fn end_preparation(
        &self,
        (workspace, worktree): (&SpaceId, Option<&WorktreeId>),
        worker: &str,
        ending: Ending,
        queued: Option<QueueEntry>,
    ) -> Ended {
        let ended = match ending {
            Ending::Failed(failure) => Ended::Failed(failure),
            Ending::Prepared => match self
                .workspace_at(&SpaceSelector::id(workspace), worktree)
                .await
            {
                Ok(workspace) => {
                    Ended::Succeeded(Box::new(Outcome::Prepared(Box::new(Prepared {
                        workspace: Box::new(workspace),
                        agent: queued,
                    }))))
                }
                Err(error) => Ended::Failed(Failure::Failed {
                    message: format!("{error:#}"),
                }),
            },
        };
        match worker_id(worker) {
            Ok((operation, _)) => (self.keep_preparation_end(workspace, operation, &ended)).await,
            Err(error) => log!("the end of preparation worker {worker} not kept: {error:#}"),
        }
        ended
    }

    /// Whether the preparation that callers follow as the operation
    /// `operation` prepares a worktree its space writes without working
    /// there, whose setup releases none of the space's own waits.
    pub fn prepares_held_worktree(&self, operation: &str) -> bool {
        match operation::of_operation(&self.store.state(), operation) {
            Ok(preparing) => preparing.is_some_and(|preparing| preparing.record.worktree.is_some()),
            Err(error) => {
                log!("the preparation of operation {operation} not read: {error:#}");
                false
            }
        }
    }

    /// Cancel the preparation that callers follow as the operation
    /// `operation`, which stops it until its agent is queued; `None` when
    /// no preparation is followed as it. Whether the worker's step is
    /// interrupted otherwise.
    pub async fn cancel_preparation(&self, operation: &str) -> Result<Option<bool>> {
        let operation = operation.to_owned();
        (self.store)
            .write(move |tx| operation::cancel(tx, &operation))
            .await
    }
}

/// Whether the agent queue refuses `space` another agent of its own, as it
/// does once a queuing step had its effect there.
async fn agent_taken(daemon: &dyn Daemon, space: &Space) -> bool {
    daemon.queue().ensure_takes_worker(space).await.is_err()
}

/// A claim of its own under which one daemon run carries out a
/// preparation's steps, so that a workspace's preparations hold no claim
/// against each other.
pub(super) fn step_claim() -> Wanted {
    let subject = format!("preparation:{}", uuid::Uuid::new_v4());
    Wanted::exclusive(ClaimKind::OperationStep, [subject])
}

#[cfg(test)]
pub(super) mod tests;
