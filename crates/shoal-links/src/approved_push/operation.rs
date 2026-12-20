use std::collections::BTreeSet;

use anyhow::{Context, Result, bail, ensure};
use shoal_daemon_base::{
    claims::ClaimId,
    operations::supervision::{Binding, worker_id},
};
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::approvals::{ApprovalRequest, DecisionStatus};
use shoal_protocol::links::approved_push::ApprovedPushAction;
use shoal_store::operation_kinds;
use shoal_store::operations::OperationId;
use shoal_store::transitions::Transition;
use shoal_store::{State, Write};

use super::decide::{self, Decision, Ending, Event, Next, Step};
use super::record::{ApprovedPushRecord, ApprovedPushState, ApprovedPushSteps};
use crate::daemon::ApprovalRecords;
use crate::operations::{LinkOperation, LinkOperationKind, LinkOperationRecord, LinkOperations};

#[derive(Debug, Clone)]
pub(super) struct ApprovedPush {
    pub(super) id: OperationId,
    pub(super) state: ApprovedPushState,
    pub(super) record: ApprovedPushRecord,
    pub(super) claimed: bool,
}

impl ApprovedPush {
    fn read(operation: &LinkOperationRecord) -> Result<Self> {
        let LinkOperation::ApprovedPush(record) = &operation.record else {
            bail!("operation {} is no approved push", operation.id);
        };
        Ok(Self {
            id: operation.id,
            state: operation.state()?,
            record: record.clone(),
            claimed: operation.claimed(),
        })
    }
}

#[derive(Debug)]
pub(super) enum Stepped {
    Worker(ApprovedPushAction),
    Decide(Box<ApprovedPushRecord>),
    Ended {
        record: Box<ApprovedPushRecord>,
        ending: Ending,
    },
}

pub(super) fn recorded(state: &State, id: OperationId) -> Result<Option<ApprovedPush>> {
    (operation_kinds::get::<LinkOperations>(state, id))
        .filter(|operation| operation.kind == LinkOperationKind::ApprovedPush)
        .map(ApprovedPush::read)
        .transpose()
}

pub(super) fn all(state: &State) -> Result<Vec<ApprovedPush>> {
    let kind = LinkOperationKind::ApprovedPush;
    (operation_kinds::of_kind::<LinkOperations>(state, kind).into_iter())
        .map(ApprovedPush::read)
        .collect()
}

pub(super) fn of_operation(state: &State, operation: &str) -> Result<Option<ApprovedPush>> {
    for push in all(state)? {
        if let Some(worker) = &push.record.worker
            && worker_id(worker)?.0 == operation
        {
            return Ok(Some(push));
        }
    }
    Ok(None)
}

pub(crate) fn of_approval(state: &State, key: &str) -> Result<Option<OperationId>> {
    let pushes = all(state)?.into_iter();
    Ok((pushes.filter(|push| push.record.approval == key))
        .map(|push| push.id)
        .next())
}

pub(crate) fn approvals(state: &State) -> Result<BTreeSet<String>> {
    Ok(all(state)?
        .into_iter()
        .map(|push| push.record.approval)
        .collect())
}

/// Claimed in the same write, so that restart recovery never finds it
/// unclaimed while it starts.
pub(super) fn begin_claimed(
    tx: &Write<'_>,
    repository: &RepositoryId,
    record: ApprovedPushRecord,
    claim: i64,
) -> Result<OperationId> {
    ensure!(
        of_approval(&tx.state(), &record.approval)?.is_none(),
        "the approval request is pushing already; wait for the push to end"
    );
    let kind = LinkOperationKind::ApprovedPush;
    let record = LinkOperation::ApprovedPush(record);
    let id = LinkOperations::start(tx, repository, kind, decide::FIRST, record);
    LinkOperations::claim(tx, id, claim)?;
    Ok(id)
}

/// `None` when the push is gone or this run claimed it already.
pub(super) fn restart(
    tx: &Write<'_>,
    approvals: &dyn ApprovalRecords,
    id: OperationId,
    claim: i64,
) -> Result<Option<ApprovedPush>> {
    let Some(push) = recorded(&tx.state(), id)?.filter(|push| !push.claimed) else {
        return Ok(None);
    };
    change(tx, approvals, &push, &Event::Restarted)?;
    LinkOperations::claim(tx, id, claim)?;
    Ok(Some(push))
}

/// Ends a push no worker started, and leaves its request to its decider.
pub(super) fn forget(
    tx: &Write<'_>,
    approvals: &dyn ApprovalRecords,
    id: OperationId,
) -> Result<()> {
    let Some(push) = recorded(&tx.state(), id)? else {
        return Ok(());
    };
    release_request(tx, approvals, &push.record.approval)?;
    LinkOperations::finish(tx, id);
    Ok(())
}

/// Recorded before the registry starts the first worker attempt. Returns
/// the key of the push's approval request.
pub fn assign(tx: &Write<'_>, id: OperationId, claim: ClaimId, worker: &str) -> Result<String> {
    let mut record = claimed(tx, id, claim)?.record;
    ensure!(
        record.worker.is_none(),
        "approved push {id} already has a worker"
    );
    record.worker = Some(worker.to_owned());
    let approval = record.approval.clone();
    LinkOperations::rewrite(tx, id, LinkOperation::ApprovedPush(record))?;
    Ok(approval)
}

fn claimed(tx: &Write<'_>, id: OperationId, claim: ClaimId) -> Result<ApprovedPush> {
    let state = tx.state();
    let operation = operation_kinds::get::<LinkOperations>(&state, id)
        .with_context(|| format!("no approved push {id} runs"))?;
    ensure!(
        operation.claim_key() == Some(shoal_store::claims::key(claim)),
        "this daemon run does not hold the claim for approved push {id}"
    );
    ApprovedPush::read(operation)
}

fn bound(tx: &Write<'_>, id: OperationId, binding: &Binding) -> Result<ApprovedPush> {
    let push = claimed(tx, id, binding.claim)?;
    ensure!(
        push.record.worker.as_deref() == Some(&binding.worker),
        "worker {} no longer carries out approved push {id}",
        binding.worker
    );
    Ok(push)
}

pub(super) fn replace(
    tx: &Write<'_>,
    id: OperationId,
    previous: &Binding,
    next: &str,
) -> Result<()> {
    let mut record = bound(tx, id, previous)?.record;
    record.worker = Some(next.to_owned());
    LinkOperations::rewrite(tx, id, LinkOperation::ApprovedPush(record))
}

pub(super) fn step(
    tx: &Write<'_>,
    approvals: &dyn ApprovalRecords,
    id: OperationId,
    binding: &Binding,
    event: &Event<'_>,
) -> Result<(Decision, Stepped)> {
    let push = bound(tx, id, binding)?;
    change(tx, approvals, &push, event)
}

/// The daemon run that holds the push's claim decides its request, whether
/// or not a worker still carries it out.
pub(super) fn conclude(
    tx: &Write<'_>,
    approvals: &dyn ApprovalRecords,
    id: OperationId,
    claim: ClaimId,
    event: &Event<'_>,
) -> Result<Stepped> {
    let push = claimed(tx, id, claim)?;
    Ok(change(tx, approvals, &push, event)?.1)
}

pub(super) fn change(
    tx: &Write<'_>,
    approvals: &dyn ApprovalRecords,
    push: &ApprovedPush,
    event: &Event<'_>,
) -> Result<(Decision, Stepped)> {
    let decision = decide::decide(push.state, &push.record, event)?;
    let stepped = apply(tx, approvals, push, decision.clone())?;
    Ok((decision, stepped))
}

fn apply(
    tx: &Write<'_>,
    approvals: &dyn ApprovalRecords,
    push: &ApprovedPush,
    decision: Decision,
) -> Result<Stepped> {
    let id = push.id;
    let record = decision.record.unwrap_or_else(|| push.record.clone());
    let state = match decision.next {
        Next::End(ending) => {
            settle_request(tx, approvals, &record, &ending)?;
            LinkOperations::finish(tx, id);
            let record = Box::new(record);
            return Ok(Stepped::Ended { record, ending });
        }
        Next::Stay => push.state,
        Next::Move(to) => {
            let moved = ApprovedPushSteps::transition(tx, &id, &[push.state], to)?;
            if moved != Transition::Moved {
                bail!("approved push {id} changed while its decision was recorded");
            }
            to
        }
    };
    if record != push.record {
        LinkOperations::rewrite(tx, id, LinkOperation::ApprovedPush(record.clone()))?;
    }
    Ok(match decide::step(state, &record) {
        Step::Worker(action) => Stepped::Worker(action),
        Step::Decide => Stepped::Decide(Box::new(record)),
    })
}

/// In the write that ends the push, so that a request never names a push
/// that ended, nor outlives the decision its push made.
fn settle_request(
    tx: &Write<'_>,
    approvals: &dyn ApprovalRecords,
    record: &ApprovedPushRecord,
    ending: &Ending,
) -> Result<()> {
    match ending {
        Ending::Decided(decided) => approvals.forget_proposal(tx, &decided.request),
        Ending::Failed(_) | Ending::Cancelled => release_request(tx, approvals, &record.approval),
    }
}

fn release_request(tx: &Write<'_>, approvals: &dyn ApprovalRecords, key: &str) -> Result<()> {
    let pushing = |request: &ApprovalRequest| {
        request.status == DecisionStatus::Pending && request.operation.is_some()
    };
    if let Some(mut request) = approvals.approval_by_key(&tx.read(), key)?.filter(pushing) {
        request.operation = None;
        approvals.save_proposal(tx, &request)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
