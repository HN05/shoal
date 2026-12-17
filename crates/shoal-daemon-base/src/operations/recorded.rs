use std::{collections::BTreeMap, sync::Arc};

use anyhow::{Context, Result};
use shoal_ids::space_ids::SpaceId;
use shoal_interface_derive::interface;
use shoal_protocol::{
    approvals::ApprovalRequest, protocol::operations::OperationSpec, space_names::SpaceSelector,
};
use shoal_store::{Write, operations::OperationId};

mod moves;
mod preparations;

pub use moves::{MoveRecords, MoveWorker};
pub use preparations::PreparationRecords;

use super::{Operations, reserved::Reserved};
use crate::{
    callers::Caller,
    claims::{Claim, ClaimId},
};

#[interface]
pub trait PushRecords: Send + Sync {
    fn save_proposal(&self, tx: &Write<'_>, request: &ApprovalRequest) -> Result<()>;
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
    pub async fn record_push(
        self: &Arc<Self>,
        mut request: ApprovalRequest,
    ) -> Result<(Recorded<'_, ()>, ApprovalRequest)> {
        let push = request
            .pending_push()
            .context("the approval request has no push")?;
        let spec = OperationSpec::Push {
            workspace: SpaceSelector::id(&request.space_id),
            approval: request.key.clone(),
            push: push.clone(),
        };
        let reservation = self.reserve(request.space_id.clone(), spec.kind(), Caller::root());
        request.start_push(reservation.id().to_owned());
        let records = self.records.pushes.clone();
        let saved = self
            .store
            .write(move |tx| {
                records.save_proposal(tx, &request)?;
                Ok(request)
            })
            .await?;
        Ok((
            Recorded {
                reservation,
                spec,
                claim: (),
            },
            saved,
        ))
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
