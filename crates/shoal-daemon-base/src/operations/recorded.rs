use std::{collections::BTreeMap, sync::Arc};

use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_interface_derive::interface;
use shoal_protocol::protocol::operations::OperationSpec;
use shoal_store::{Write, operations::OperationId};

mod merges;
mod moves;
mod preparations;
mod unmerges;

pub use merges::MergeRecords;
pub use moves::{MoveRecords, MoveWorker};
pub use preparations::PreparationRecords;
pub use unmerges::UnmergeRecords;

use super::{Operations, reserved::Reserved};
use crate::{
    callers::Caller,
    claims::{Claim, ClaimId},
};

#[interface]
pub trait PushRecords: Send + Sync {
    /// Records `worker` as the approved push's, and its operation as the
    /// one its approval request names.
    fn assign_push(
        &self,
        tx: &Write<'_>,
        id: OperationId,
        claim: ClaimId,
        worker: &str,
    ) -> Result<()>;
}

#[interface]
pub trait RevertRecords: Send + Sync {
    fn assign_revert(
        &self,
        tx: &Write<'_>,
        id: OperationId,
        claim: ClaimId,
        worker: &str,
    ) -> Result<()>;
}

#[interface]
pub trait PullOpeningRecords: Send + Sync {
    fn assign_pull_opening(
        &self,
        tx: &Write<'_>,
        id: OperationId,
        claim: ClaimId,
        worker: &str,
    ) -> Result<()>;
}

pub struct Records {
    pub moves: Arc<dyn MoveRecords>,
    pub preparations: Arc<dyn PreparationRecords>,
    pub pushes: Arc<dyn PushRecords>,
    pub reverts: Arc<dyn RevertRecords>,
    pub pull_openings: Arc<dyn PullOpeningRecords>,
    pub unmerges: Arc<dyn UnmergeRecords>,
    pub merges: Arc<dyn MergeRecords>,
}

#[cfg(any(test, feature = "test-support"))]
impl Default for Records {
    fn default() -> Self {
        Self {
            moves: Arc::new(crate::Absent),
            preparations: Arc::new(crate::Absent),
            pushes: Arc::new(crate::Absent),
            reverts: Arc::new(crate::Absent),
            pull_openings: Arc::new(crate::Absent),
            unmerges: Arc::new(crate::Absent),
            merges: Arc::new(crate::Absent),
        }
    }
}

/// Only the registry can reserve a worker and bind it to its record.
///
/// ```compile_fail,E0624
/// # use shoal_daemon_base::{callers::Caller, operations::Operations};
/// # use shoal_protocol::protocol::operations::OperationSpec;
/// # use shoal_ids::space_ids::SpaceId;
/// # async fn bypass(operations: &std::sync::Arc<Operations>, space: SpaceId) {
/// let spec = OperationSpec::Revert { revert: 1 };
/// let reserved = operations.reserve(space, spec.kind(), Caller::root());
/// reserved.start(spec, None).await.unwrap();
/// # }
/// ```
#[must_use]
pub struct Recorded<'a, C> {
    reservation: Reserved<'a>,
    spec: OperationSpec,
    claim: C,
}

impl<C> Recorded<'_, C> {
    pub fn id(&self) -> &str {
        self.reservation.id()
    }

    pub async fn start(self, env: Option<BTreeMap<String, String>>) -> Result<(String, C)> {
        let id = self.reservation.start(self.spec, env).await?;
        Ok((id, self.claim))
    }
}

impl Recorded<'_, Claim> {
    pub async fn start_supervised(
        self,
        env: Option<BTreeMap<String, String>>,
        owner: Arc<dyn super::supervision::Owner>,
    ) -> Result<String> {
        super::supervision::start(self.reservation, self.spec, self.claim, env, owner).await
    }
}

impl Operations {
    /// Reserve the worker of the approved push `id` in the space
    /// `workspace`, which this run holds `claim` for, and record it as the
    /// push's. The push acts with the root's scope, as the approval lets it.
    pub async fn record_approved_push(
        self: &Arc<Self>,
        workspace: SpaceId,
        id: OperationId,
        claim: Claim,
    ) -> Result<Recorded<'_, Claim>> {
        let spec = OperationSpec::Push { push: id.into() };
        let reservation = self.reserve(workspace, spec.kind(), Caller::root());
        let worker = reservation.id().to_owned();
        let carrier = claim.id();
        let records = self.records.pushes.clone();
        self.store
            .write(move |tx| records.assign_push(tx, id, carrier, &worker))
            .await?;
        Ok(Recorded {
            reservation,
            spec,
            claim,
        })
    }

    pub async fn record_revert<'a>(
        self: &'a Arc<Self>,
        from: SpaceId,
        id: OperationId,
        claim: Claim,
        caller: &'a Caller,
    ) -> Result<Recorded<'a, Claim>> {
        let spec = OperationSpec::Revert { revert: id.into() };
        let reservation = self.reserve(from, spec.kind(), caller);
        let worker = reservation.id().to_owned();
        let carrier = claim.id();
        let records = self.records.reverts.clone();
        self.store
            .write(move |tx| records.assign_revert(tx, id, carrier, &worker))
            .await?;
        Ok(Recorded {
            reservation,
            spec,
            claim,
        })
    }

    /// Reserve the worker of the PR opening `id` in the space `workspace`,
    /// which this run holds `claim` for, and record it as the opening's.
    pub async fn record_pull_opening<'a>(
        self: &'a Arc<Self>,
        workspace: SpaceId,
        id: OperationId,
        claim: Claim,
        caller: &'a Caller,
    ) -> Result<Recorded<'a, Claim>> {
        let spec = OperationSpec::OpenPull { opening: id.into() };
        let reservation = self.reserve(workspace, spec.kind(), caller);
        let worker = reservation.id().to_owned();
        let carrier = claim.id();
        let records = self.records.pull_openings.clone();
        self.store
            .write(move |tx| records.assign_pull_opening(tx, id, carrier, &worker))
            .await?;
        Ok(Recorded {
            reservation,
            spec,
            claim,
        })
    }
}
