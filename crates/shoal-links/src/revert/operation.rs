use anyhow::{Context, Result, bail, ensure};
use shoal_daemon_base::{
    claims::ClaimId,
    operations::supervision::{Binding, worker_id},
};
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::links::revert::RevertAction;
use shoal_refs::BranchName;
use shoal_store::operation_kinds;
use shoal_store::operations::OperationId;
use shoal_store::transitions::Transition;
use shoal_store::{State, Write};

use super::decide::{self, Decision, Ending, Event, Next};
use super::record::{RevertRecord, RevertState, RevertSteps};
use crate::operations::{LinkOperation, LinkOperationKind, LinkOperationRecord, LinkOperations};

/// A revert as its operation records it.
#[derive(Debug, Clone)]
pub(super) struct Revert {
    pub(super) id: OperationId,
    pub(super) repository: RepositoryId,
    pub(super) state: RevertState,
    pub(super) record: RevertRecord,
    pub(super) claimed: bool,
}

impl Revert {
    /// Refuses a state the kind lacks, and a record of another kind.
    fn read(operation: &LinkOperationRecord) -> Result<Self> {
        let LinkOperation::Revert(record) = &operation.record else {
            bail!("operation {} is no revert", operation.id);
        };
        Ok(Self {
            id: operation.id,
            repository: operation.subject.clone(),
            state: operation.state()?,
            record: record.clone(),
            claimed: operation.claimed(),
        })
    }
}

/// What a decision left of a revert: the step its worker takes next, or
/// how it ended.
#[derive(Debug)]
pub(super) enum Stepped {
    Next(RevertAction),
    Ended {
        record: Box<RevertRecord>,
        ending: Ending,
    },
}

/// The revert `id`, while it runs.
pub(super) fn recorded(state: &State, id: OperationId) -> Result<Option<Revert>> {
    (operation_kinds::get::<LinkOperations>(state, id))
        .filter(|operation| operation.kind == LinkOperationKind::Revert)
        .map(Revert::read)
        .transpose()
}

/// Every revert that runs, oldest first.
pub(super) fn all(state: &State) -> Result<Vec<Revert>> {
    let kind = LinkOperationKind::Revert;
    (operation_kinds::of_kind::<LinkOperations>(state, kind).into_iter())
        .map(Revert::read)
        .collect()
}

pub(super) fn of_operation(state: &State, operation: &str) -> Result<Option<Revert>> {
    for revert in all(state)? {
        if let Some(worker) = &revert.record.worker
            && worker_id(worker)?.0 == operation
        {
            return Ok(Some(revert));
        }
    }
    Ok(None)
}

/// The branches the Git reverts of `repository` hold for the workspaces
/// they create.
pub(super) fn reserved_branches(
    state: &State,
    repository: &RepositoryId,
) -> Result<Vec<BranchName>> {
    let reverts = all(state)?.into_iter();
    Ok((reverts.filter(|revert| revert.repository == *repository))
        .filter_map(|revert| revert.record.git)
        .map(|git| BranchName::from(git.name.as_str()))
        .collect())
}

/// Record a new revert of `record` in `repository`. Refuses a branch
/// another revert holds, which one that began meanwhile took.
pub(super) fn begin(
    tx: &Write<'_>,
    repository: &RepositoryId,
    record: RevertRecord,
) -> Result<OperationId> {
    if let Some(git) = &record.git {
        let reserved = reserved_branches(&tx.state(), repository)?;
        ensure!(
            !reserved.contains(&BranchName::from(git.name.as_str())),
            "another revert took the branch {} meanwhile; run shoal pr revert again",
            git.name
        );
    }
    let (kind, first) = (LinkOperationKind::Revert, decide::first(&record));
    Ok(LinkOperations::start(
        tx,
        repository,
        kind,
        first,
        LinkOperation::Revert(record),
    ))
}

/// Record a new revert of `record` in `repository`, claimed by this daemon
/// run under `claim` in the same write, so that restart recovery never
/// finds it unclaimed while it starts.
pub(super) fn begin_claimed(
    tx: &Write<'_>,
    repository: &RepositoryId,
    record: RevertRecord,
    claim: i64,
) -> Result<OperationId> {
    let id = begin(tx, repository, record)?;
    LinkOperations::claim(tx, id, claim)?;
    Ok(id)
}

/// Restart the revert `id`, which an earlier daemon run left, as `created`
/// says of its workspace, and claim it under `claim` where it goes on.
/// Leaves a revert that is gone, or that this run claimed already, as one
/// that began meanwhile is.
pub(super) fn restart(
    tx: &Write<'_>,
    id: OperationId,
    created: Option<&SpaceId>,
    claim: i64,
) -> Result<Option<(Revert, Stepped)>> {
    let Some(revert) = recorded(&tx.state(), id)?.filter(|revert| !revert.claimed) else {
        return Ok(None);
    };
    let (_, stepped) = change(tx, &revert, &Event::Restarted { created })?;
    if let Stepped::Next(_) = stepped {
        LinkOperations::claim(tx, id, claim)?;
    }
    Ok(Some((revert, stepped)))
}

pub fn assign(tx: &Write<'_>, id: OperationId, claim: ClaimId, worker: &str) -> Result<()> {
    let mut record = claimed(tx, id, claim)?.record;
    ensure!(record.worker.is_none(), "revert {id} already has a worker");
    record.worker = Some(worker.to_owned());
    LinkOperations::rewrite(tx, id, LinkOperation::Revert(record))
}

fn claimed(tx: &Write<'_>, id: OperationId, claim: ClaimId) -> Result<Revert> {
    let state = tx.state();
    let operation = operation_kinds::get::<LinkOperations>(&state, id)
        .with_context(|| format!("no revert {id} runs"))?;
    ensure!(
        operation.claim_key() == Some(shoal_store::claims::key(claim)),
        "the worker does not hold the claim for revert {id}"
    );
    Revert::read(operation)
}

fn bound(tx: &Write<'_>, id: OperationId, binding: &Binding) -> Result<Revert> {
    let revert = claimed(tx, id, binding.claim)?;
    ensure!(
        revert.record.worker.as_deref() == Some(&binding.worker),
        "worker {} no longer carries out revert {id}",
        binding.worker
    );
    Ok(revert)
}

pub(super) fn replace(
    tx: &Write<'_>,
    id: OperationId,
    previous: &Binding,
    next: &str,
) -> Result<()> {
    let mut record = bound(tx, id, previous)?.record;
    record.worker = Some(next.to_owned());
    LinkOperations::rewrite(tx, id, LinkOperation::Revert(record))
}

pub(super) fn step(
    tx: &Write<'_>,
    id: OperationId,
    binding: &Binding,
    event: &Event<'_>,
) -> Result<(Decision, Stepped)> {
    let revert = bound(tx, id, binding)?;
    change(tx, &revert, event)
}

/// Decide what `event`, an event of the daemon's, changes of `revert`,
/// record it, and return what follows with the decision.
pub(super) fn change(
    tx: &Write<'_>,
    revert: &Revert,
    event: &Event<'_>,
) -> Result<(Decision, Stepped)> {
    let decision = decide::decide(revert.state, &revert.record, event)?;
    let stepped = apply(tx, revert, decision.clone())?;
    Ok((decision, stepped))
}

/// Record what `decision` changed of `revert`, forgetting a revert that
/// ended.
fn apply(tx: &Write<'_>, revert: &Revert, decision: Decision) -> Result<Stepped> {
    let id = revert.id;
    let record = decision.record.unwrap_or_else(|| revert.record.clone());
    let state = match decision.next {
        Next::End(ending) => {
            LinkOperations::finish(tx, id);
            let record = Box::new(record);
            return Ok(Stepped::Ended { record, ending });
        }
        Next::Stay => revert.state,
        Next::Move(to) => {
            let moved = RevertSteps::transition(tx, &id, &[revert.state], to)?;
            if moved != Transition::Moved {
                bail!("revert {id} changed while its decision was recorded");
            }
            to
        }
    };
    if record != revert.record {
        LinkOperations::rewrite(tx, id, LinkOperation::Revert(record.clone()))?;
    }
    let action = decide::action(state, &record, &revert.repository)?;
    Ok(Stepped::Next(action))
}

#[cfg(test)]
mod tests;
