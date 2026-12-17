use anyhow::{Context, Result, bail, ensure};
use shoal_daemon_base::{
    claims::ClaimId,
    operations::supervision::{Binding, worker_id},
};
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::links::pull_opening::PullOpeningAction;
use shoal_store::operation_kinds;
use shoal_store::operations::OperationId;
use shoal_store::transitions::Transition;
use shoal_store::{State, Write};

use super::decide::{self, Decision, Ending, Event, Next};
use super::record::{PostedPull, PullOpeningRecord, PullOpeningState, PullOpeningSteps};
use crate::operations::{LinkOperation, LinkOperationKind, LinkOperationRecord, LinkOperations};

/// A PR opening as its operation records it.
#[derive(Debug, Clone)]
pub(super) struct PullOpening {
    pub(super) id: OperationId,
    pub(super) state: PullOpeningState,
    pub(super) record: PullOpeningRecord,
    pub(super) claimed: bool,
}

impl PullOpening {
    /// Refuses a state the kind lacks, and a record of another kind.
    fn read(operation: &LinkOperationRecord) -> Result<Self> {
        let LinkOperation::PullOpening(record) = &operation.record else {
            bail!("operation {} is no PR opening", operation.id);
        };
        Ok(Self {
            id: operation.id,
            state: operation.state()?,
            record: record.clone(),
            claimed: operation.claimed(),
        })
    }
}

/// What a decision left of a PR opening: the step its worker takes next,
/// or how it ended.
#[derive(Debug)]
pub(super) enum Stepped {
    Next(PullOpeningAction),
    Ended {
        record: Box<PullOpeningRecord>,
        ending: Ending,
    },
}

/// The PR opening `id`, while it runs.
pub(super) fn recorded(state: &State, id: OperationId) -> Result<Option<PullOpening>> {
    (operation_kinds::get::<LinkOperations>(state, id))
        .filter(|operation| operation.kind == LinkOperationKind::PullOpening)
        .map(PullOpening::read)
        .transpose()
}

/// Every PR opening that runs, oldest first.
pub(super) fn all(state: &State) -> Result<Vec<PullOpening>> {
    let kind = LinkOperationKind::PullOpening;
    (operation_kinds::of_kind::<LinkOperations>(state, kind).into_iter())
        .map(PullOpening::read)
        .collect()
}

/// The PR opening that the operation `operation` carries out.
pub(super) fn of_operation(state: &State, operation: &str) -> Result<Option<PullOpening>> {
    for opening in all(state)? {
        if let Some(worker) = &opening.record.worker
            && worker_id(worker)?.0 == operation
        {
            return Ok(Some(opening));
        }
    }
    Ok(None)
}

/// Record a new PR opening of `record` in `repository`, claimed by this
/// daemon run under `claim` in the same write, so that restart recovery
/// never finds it unclaimed while it starts.
pub(crate) fn begin_claimed(
    tx: &Write<'_>,
    repository: &RepositoryId,
    record: PullOpeningRecord,
    claim: i64,
) -> Result<OperationId> {
    let kind = LinkOperationKind::PullOpening;
    let record = LinkOperation::PullOpening(record);
    let id = LinkOperations::start(tx, repository, kind, decide::FIRST, record);
    LinkOperations::claim(tx, id, claim)?;
    Ok(id)
}

/// Restart the PR opening `id`, which an earlier daemon run left, and
/// claim it under `claim` where it goes on. Leaves an opening that is
/// gone, or that this run claimed already, as one that began meanwhile is.
pub(super) fn restart(
    tx: &Write<'_>,
    id: OperationId,
    claim: i64,
) -> Result<Option<(PullOpening, Stepped)>> {
    let Some(opening) = recorded(&tx.state(), id)?.filter(|opening| !opening.claimed) else {
        return Ok(None);
    };
    let (_, stepped) = change(tx, &opening, &Event::Restarted)?;
    if let Stepped::Next(_) = stepped {
        LinkOperations::claim(tx, id, claim)?;
    }
    Ok(Some((opening, stepped)))
}

/// Record that the operation `worker`, which holds `claim`, carries out
/// the PR opening `id`, before the registry assigns its first worker
/// attempt. Refuses an opening another claim carries out, and one that has
/// a worker.
pub fn assign(tx: &Write<'_>, id: OperationId, claim: ClaimId, worker: &str) -> Result<()> {
    let mut record = claimed(tx, id, claim)?.record;
    ensure!(
        record.worker.is_none(),
        "PR opening {id} already has a worker"
    );
    record.worker = Some(worker.to_owned());
    LinkOperations::rewrite(tx, id, LinkOperation::PullOpening(record))
}

fn claimed(tx: &Write<'_>, id: OperationId, claim: ClaimId) -> Result<PullOpening> {
    let state = tx.state();
    let operation = operation_kinds::get::<LinkOperations>(&state, id)
        .with_context(|| format!("no PR opening {id} runs"))?;
    ensure!(
        operation.claim_key() == Some(shoal_store::claims::key(claim)),
        "the worker does not hold the claim for PR opening {id}"
    );
    PullOpening::read(operation)
}

fn bound(tx: &Write<'_>, id: OperationId, binding: &Binding) -> Result<PullOpening> {
    let opening = claimed(tx, id, binding.claim)?;
    ensure!(
        opening.record.worker.as_deref() == Some(&binding.worker),
        "worker {} no longer carries out PR opening {id}",
        binding.worker
    );
    Ok(opening)
}

/// Record that the worker attempt `next` carries out the PR opening `id`
/// in place of `previous`.
pub(super) fn replace(
    tx: &Write<'_>,
    id: OperationId,
    previous: &Binding,
    next: &str,
) -> Result<()> {
    let mut record = bound(tx, id, previous)?.record;
    record.worker = Some(next.to_owned());
    LinkOperations::rewrite(tx, id, LinkOperation::PullOpening(record))
}

/// The record of the PR opening `id`, where it runs for `workspace`.
pub(crate) fn of_workspace(
    state: &State,
    id: OperationId,
    workspace: &SpaceId,
) -> Result<Option<PullOpeningRecord>> {
    let opening = recorded(state, id)?.filter(|opening| opening.record.workspace == *workspace);
    Ok(opening.map(|opening| opening.record))
}

/// Keep `posted` on the PR opening `id`. Leaves one that ended meanwhile.
pub(crate) fn keep_posted(tx: &Write<'_>, id: OperationId, posted: PostedPull) -> Result<()> {
    let Some(opening) = recorded(&tx.state(), id)? else {
        return Ok(());
    };
    let record = PullOpeningRecord {
        posted: Some(posted),
        ..opening.record
    };
    LinkOperations::rewrite(tx, id, LinkOperation::PullOpening(record))
}

/// Decide what `event` changes of the PR opening `id` that `binding`
/// carries out, record it, and return what follows with the decision.
/// Refuses a worker attempt other than the one the opening records.
pub(super) fn step(
    tx: &Write<'_>,
    id: OperationId,
    binding: &Binding,
    event: &Event<'_>,
) -> Result<(Decision, Stepped)> {
    let opening = bound(tx, id, binding)?;
    change(tx, &opening, event)
}

/// Decide what `event` changes of `opening`, record it, and return what
/// follows with the decision.
pub(super) fn change(
    tx: &Write<'_>,
    opening: &PullOpening,
    event: &Event<'_>,
) -> Result<(Decision, Stepped)> {
    let decision = decide::decide(opening.state, &opening.record, event)?;
    let stepped = apply(tx, opening, decision.clone())?;
    Ok((decision, stepped))
}

/// Record what `decision` changed of `opening`, forgetting an opening that
/// ended.
fn apply(tx: &Write<'_>, opening: &PullOpening, decision: Decision) -> Result<Stepped> {
    let id = opening.id;
    let record = decision.record.unwrap_or_else(|| opening.record.clone());
    let state = match decision.next {
        Next::End(ending) => {
            LinkOperations::finish(tx, id);
            let record = Box::new(record);
            return Ok(Stepped::Ended { record, ending });
        }
        Next::Stay => opening.state,
        Next::Move(to) => {
            let moved = PullOpeningSteps::transition(tx, &id, &[opening.state], to)?;
            if moved != Transition::Moved {
                bail!("PR opening {id} changed while its decision was recorded");
            }
            to
        }
    };
    if record != opening.record {
        LinkOperations::rewrite(tx, id, LinkOperation::PullOpening(record.clone()))?;
    }
    Ok(Stepped::Next(decide::action(state, &record)))
}

#[cfg(test)]
mod tests;
