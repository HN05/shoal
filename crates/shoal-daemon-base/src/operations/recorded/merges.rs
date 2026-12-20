use std::sync::Arc;

use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_interface_derive::interface;
use shoal_protocol::{
    model::MergeOptions, protocol::operations::OperationSpec, space_names::SpaceSelector,
};
use shoal_store::{Write, operations::OperationId};

use super::{Operations, Recorded};
use crate::{
    callers::Caller,
    claims::{Claim, ClaimId},
};

#[interface]
pub trait MergeRecords: Send + Sync {
    fn assign_merge(
        &self,
        tx: &Write<'_>,
        id: OperationId,
        claim: ClaimId,
        worker: &str,
    ) -> Result<()>;
}

impl Operations {
    /// Reserve the worker that merges `workspace`'s branch as `options`
    /// say for the merge `id`, which this run holds `claim` for, and record
    /// it as that merge's.
    pub async fn record_merge<'a>(
        self: &'a Arc<Self>,
        workspace: SpaceId,
        options: MergeOptions,
        id: OperationId,
        claim: Claim,
        caller: &'a Caller,
    ) -> Result<Recorded<'a, Claim>> {
        let spec = OperationSpec::Merge {
            workspace: SpaceSelector::id(&workspace),
            options,
        };
        let reservation = self.reserve(workspace, spec.kind(), caller);
        let worker = reservation.id().to_owned();
        let carrier = claim.id();
        let records = self.records.merges.clone();
        self.store
            .write(move |tx| records.assign_merge(tx, id, carrier, &worker))
            .await?;
        Ok(Recorded {
            reservation,
            spec,
            claim,
        })
    }
}
