use std::{collections::BTreeMap, sync::Arc};

use anyhow::{Context, Result};
use shoal_daemon_base::claims::{Claim, ClaimKind, Wanted};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::SpaceSelector;
use shoal_store::operations::OperationId;

use super::decide;
use super::operation;
use super::owner::UnmergeOwner;
use super::record::PlannedUnmerge;
use crate::{Spaces, daemon::Daemon, git, log, model::Workspace, scope::Caller};

impl Spaces {
    /// Plan the unmerge of `workspace`'s latest local merge, which `caller`
    /// may need approval for, record it, and start its worker, which acts
    /// as `caller` in `env`. Returns the ID of the operation callers follow,
    /// whichever worker carries the unmerge out.
    pub(crate) async fn start_unmerge(
        &self,
        daemon: &Arc<dyn Daemon>,
        workspace: &Workspace,
        env: Option<BTreeMap<String, String>>,
        caller: &Caller,
    ) -> Result<String> {
        let planned = self.plan_unmerge(&**daemon, workspace, caller).await?;
        let record = decide::begun(planned, caller.space_id.clone());
        let id = workspace.id.clone();
        let claimed = (self.claims)
            .try_take_recorded(step_claim(), move |tx, claim| {
                operation::begin(tx, &id, record, claim).map(Some)
            })
            .await?;
        let (claim, unmerge) = claimed.context("the new unmerge was not claimed")?;
        let workspace = workspace.id.clone();
        (self.start_unmerge_worker(daemon, (unmerge, workspace), claim, env, caller)).await
    }

    /// The unmerge's plan, read under the repository's Git gate so that no
    /// merge or unmerge changes the default branch meanwhile.
    async fn plan_unmerge(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
        caller: &Caller,
    ) -> Result<PlannedUnmerge> {
        let _git = self.gates.lock_git(workspace.repository_id()).await;
        let plan = (self.prepare_unmerge(daemon, &SpaceSelector::id(&workspace.id))).await?;
        self.authorize_unmerge(daemon, &plan, caller).await?;
        let branch = git::status::local_branch_commit(&plan.repo.path, &plan.branch).await?;
        Ok(PlannedUnmerge::of(&plan, branch.is_none()))
    }

    /// Start the first worker of the unmerge `id` in `workspace`, which this
    /// run holds `claim` for, acting as `caller`, and return the ID of its
    /// operation. The operation replaces a worker it loses until the
    /// unmerge ends, which releases the claim. A worker that does not start
    /// forgets the unmerge.
    pub(super) async fn start_unmerge_worker(
        &self,
        daemon: &Arc<dyn Daemon>,
        (id, workspace): (OperationId, SpaceId),
        claim: Claim,
        env: Option<BTreeMap<String, String>>,
        caller: &Caller,
    ) -> Result<String> {
        let owner = Arc::new(UnmergeOwner {
            daemon: daemon.clone(),
            id,
        });
        let started = async {
            let recording = (self.operations).record_unmerge(workspace, id, claim, caller);
            recording.await?.start_supervised(env, owner).await
        };
        let started = started.await;
        if started.is_err() {
            self.forget_unmerge(id).await;
        }
        started
    }

    async fn forget_unmerge(&self, id: OperationId) {
        let forgetting = (self.store).write(move |tx| {
            operation::forget(tx, id);
            Ok(())
        });
        if let Err(error) = forgetting.await {
            log!("unmerge {id} not forgotten: {error:#}");
        }
    }
}

/// A claim of its own under which one daemon run carries out an unmerge's
/// steps.
pub(super) fn step_claim() -> Wanted {
    let subject = format!("unmerge:{}", uuid::Uuid::new_v4());
    Wanted::exclusive(ClaimKind::OperationStep, [subject])
}
