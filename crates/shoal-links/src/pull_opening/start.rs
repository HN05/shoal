use std::{collections::BTreeMap, sync::Arc};

use anyhow::{Context, Result};
use shoal_daemon_base::callers::Caller;
use shoal_daemon_base::claims::{Claim, ClaimKind, Wanted};
use shoal_forge_types::items::create::PullOptions;
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::space_names::SpaceSelector;
use shoal_store::operations::OperationId;

use super::operation;
use super::record::PullOpeningRecord;
use crate::{Links, daemon::Daemon};

impl Links {
    pub async fn start_pull_opening(
        self: &Arc<Self>,
        daemon: Arc<dyn Daemon>,
        selector: &SpaceSelector,
        options: PullOptions,
        env: Option<BTreeMap<String, String>>,
        caller: &Caller,
    ) -> Result<String> {
        let workspace = daemon.spaces().workspace(selector).await?;
        let record = PullOpeningRecord {
            workspace: workspace.id.clone(),
            scope: caller.space_id.clone(),
            options,
            push_held: false,
            worker: None,
            cancelled: false,
            resumed: false,
            posted: None,
        };
        let repository = workspace.repository_id();
        (self.record_pull_opening(daemon, repository, record, (env, caller))).await
    }

    pub(super) async fn record_pull_opening(
        self: &Arc<Self>,
        daemon: Arc<dyn Daemon>,
        repository: &RepositoryId,
        record: PullOpeningRecord,
        (env, caller): (Option<BTreeMap<String, String>>, &Caller),
    ) -> Result<String> {
        let (workspace, repository) = (record.workspace.clone(), repository.clone());
        let subject = format!("pull-opening:{}", uuid::Uuid::new_v4());
        let wanted = Wanted::exclusive(ClaimKind::OperationStep, [subject]);
        let claimed = (self.claims)
            .try_take_recorded(wanted, move |tx, claim| {
                operation::begin_claimed(tx, &repository, record, claim.into()).map(Some)
            })
            .await?;
        let (claim, id) = claimed.context("the new PR opening was not claimed")?;
        let started = self
            .start_pull_opening_worker(daemon, id, claim, &workspace, (env, caller))
            .await;
        if started.is_err() {
            self.forget_pull_opening(id).await;
        }
        started
    }

    pub(super) async fn start_pull_opening_worker(
        self: &Arc<Self>,
        daemon: Arc<dyn Daemon>,
        id: OperationId,
        claim: Claim,
        workspace: &SpaceId,
        (env, caller): (Option<BTreeMap<String, String>>, &Caller),
    ) -> Result<String> {
        let carrier = claim.id();
        let recorded = (self.operations)
            .record_pull_opening(workspace.clone(), id, claim, caller)
            .await?;
        let owner = super::owner::PullOpeningOwner::register(self, daemon, id, carrier);
        recorded.start_supervised(env, owner).await
    }
}

#[cfg(test)]
mod tests;
