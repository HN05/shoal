use std::{collections::BTreeMap, sync::Arc};

use anyhow::{Context, Result};
use shoal_daemon_base::claims::{Claim, ClaimKind, Wanted};
use shoal_daemon_base::log;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    approvals::{ApprovalRequest, ProposalDecision},
    model::Workspace,
};
use shoal_store::operations::OperationId;

use super::{operation, owner::ApprovedPushOwner, record::ApprovedPushRecord};
use crate::{Links, daemon::Daemon, pushes::push_current};

impl Links {
    pub(crate) async fn start_approved_push(
        self: &Arc<Self>,
        daemon: &dyn Daemon,
        mut request: ApprovalRequest,
        workspace: Option<&Workspace>,
        decision: &ProposalDecision,
        env: Option<BTreeMap<String, String>>,
    ) -> Result<ApprovalRequest> {
        self.gates.admit()?;
        let workspace = workspace.context("the workspace that asked for the push is gone")?;
        daemon.spaces().verify_worktree(workspace).await?;
        if !push_current(workspace, &request).await? {
            return Err(self.outdate_push(daemon, &request).await);
        }
        request.edit(decision);
        let record = ApprovedPushRecord {
            workspace: workspace.id.clone(),
            approval: request.key.clone(),
            push: (request.pending_push())
                .context("the approval request has no push")?
                .clone(),
            worker: None,
            cancelled: false,
        };
        let id = self
            .record_approved_push(workspace, &request, record, env)
            .await?;
        let key = request.key.clone();
        let started = self.approval_by_key(&key).await?;
        started.with_context(|| format!("approval request {key} went while push {id} started"))
    }

    async fn record_approved_push(
        self: &Arc<Self>,
        workspace: &Workspace,
        request: &ApprovalRequest,
        record: ApprovedPushRecord,
        env: Option<BTreeMap<String, String>>,
    ) -> Result<OperationId> {
        let (request, repository) = (request.clone(), workspace.repository_id().clone());
        let records = self.records.clone();
        let subject = format!("approved-push:{}", uuid::Uuid::new_v4());
        let wanted = Wanted::exclusive(ClaimKind::OperationStep, [subject]);
        let claimed = (self.claims)
            .try_take_recorded(wanted, move |tx, claim| {
                records.approvals().save_proposal(tx, &request)?;
                operation::begin_claimed(tx, &repository, record, claim.into()).map(Some)
            })
            .await?;
        let (claim, id) = claimed.context("the new approved push was not claimed")?;
        let started = self
            .start_approved_push_worker(id, claim, &workspace.id, env)
            .await;
        if started.is_err() {
            self.forget_approved_push(id).await;
        }
        started.map(|_| id)
    }

    pub(super) async fn start_approved_push_worker(
        self: &Arc<Self>,
        id: OperationId,
        claim: Claim,
        workspace: &SpaceId,
        env: Option<BTreeMap<String, String>>,
    ) -> Result<String> {
        let carrier = claim.id();
        let recorded = (self.operations)
            .record_approved_push(workspace.clone(), id, claim)
            .await?;
        let owner = ApprovedPushOwner::register(self, id, carrier);
        recorded.start_supervised(env, owner).await
    }

    async fn forget_approved_push(&self, id: OperationId) {
        let records = self.records.clone();
        let forgotten = (self.store)
            .write(move |tx| operation::forget(tx, records.approvals(), id))
            .await;
        if let Err(error) = forgotten {
            log!("approved push {id} not forgotten: {error:#}");
        }
    }
}
