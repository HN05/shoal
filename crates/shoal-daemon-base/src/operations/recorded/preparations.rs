use std::sync::Arc;

use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_ids::worktree_ids::WorktreeId;
use shoal_interface_derive::interface;
use shoal_protocol::{
    protocol::operations::{OperationSpec, Preparation},
    space_names::SpaceSelector,
};
use shoal_store::{Write, operations::OperationId};

use super::{Operations, Recorded};
use crate::{
    callers::Caller,
    claims::{Claim, ClaimId},
};

#[interface]
pub trait PreparationRecords: Send + Sync {
    fn assign_preparation(
        &self,
        tx: &Write<'_>,
        id: OperationId,
        claim: ClaimId,
        worker: &str,
    ) -> Result<()>;
}

impl Operations {
    /// Reserve the worker that takes `steps` of the preparation `id` in
    /// `workspace`, or in the worktree `worktree` that space writes, and
    /// record it as that preparation's.
    pub async fn record_preparation<'a>(
        self: &'a Arc<Self>,
        (workspace, worktree): (SpaceId, Option<WorktreeId>),
        steps: Preparation,
        id: OperationId,
        claim: Claim,
        caller: &'a Caller,
    ) -> Result<Recorded<'a, Claim>> {
        let spec = OperationSpec::Prepare {
            worktree,
            workspace: SpaceSelector::id(&workspace),
            steps,
        };
        let reservation = self.reserve(workspace, spec.kind(), caller);
        let worker = reservation.id().to_owned();
        let carrier = claim.id();
        let records = self.records.preparations.clone();
        self.store
            .write(move |tx| records.assign_preparation(tx, id, carrier, &worker))
            .await?;
        Ok(Recorded {
            reservation,
            spec,
            claim,
        })
    }
}
