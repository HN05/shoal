use anyhow::{Context, Result, bail, ensure};
use shoal_daemon_base::claims::ClaimId;
use shoal_daemon_base::operations::supervision::{Binding, worker_id};
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::protocol::operations::Failure;
use shoal_protocol::protocol::operations::merge::{MergeAction, MergeEvent};
use shoal_protocol::state::SpaceOperationKind;
use shoal_store::operation_kinds;
use shoal_store::operations::OperationId;
use shoal_store::transitions::Transition;
use shoal_store::{State, Write};

use super::decide::{self, Decision, Ending, Event, Next};
use super::record::{MergeRecord, MergeState, MergeSteps, PlannedMerge};
use crate::space_operations::{SpaceOperation, SpaceOperationRecord, SpaceOperations};

/// A local merge as its operation records it.
#[derive(Debug, Clone)]
pub(super) struct Merging {
    pub(super) id: OperationId,
    pub(super) workspace: SpaceId,
    pub(super) state: MergeState,
    pub(super) record: MergeRecord,
    /// The claim under which this daemon run carries it out; none for one
    /// a restart cut off.
    pub(super) claim: Option<ClaimId>,
}

impl Merging {
    /// Refuses a state the kind lacks, and a record of another kind.
    fn read(operation: &SpaceOperationRecord) -> Result<Self> {
        let (id, kind) = (operation.id, operation.kind);
        let SpaceOperation::Merge(record) = &operation.record else {
            bail!("the record of the {kind} operation {id} is no merge's");
        };
        Ok(Self {
            id,
            workspace: operation.subject.clone(),
            state: operation.state()?,
            record: (**record).clone(),
            claim: operation.claim(),
        })
    }

    /// The operation its callers follow, whichever worker carries it out.
    fn operation(&self) -> Result<Option<&str>> {
        let worker = self.record.worker.as_deref();
        worker.map(|worker| Ok(worker_id(worker)?.0)).transpose()
    }
}

/// What a decision left of a merge.
pub(super) enum Applied {
    Stands(Box<Merging>),
    Ended(Ending),
}

/// What a worker's report left of the merge in `workspace` that the worker
/// of `binding` carries out.
pub(super) struct Reported {
    pub(super) binding: Binding,
    pub(super) workspace: SpaceId,
    pub(super) reply: Reply,
}

#[derive(Debug)]
pub(super) enum Reply {
    /// The step the worker takes next, which the merge `advanced` to unless
    /// it stood there already.
    Step { action: MergeAction, advanced: bool },
    /// The merge ended, as `record` left it.
    Ended {
        record: Box<MergeRecord>,
        ending: Ending,
    },
}

/// How a merge goes on once its worker is lost.
#[derive(Debug)]
pub(super) enum Recovered {
    /// The next worker repeats the step it stands at.
    Repeats,
    /// The next worker takes the step it moved to.
    Advanced,
    Ended {
        record: Box<MergeRecord>,
        ending: Ending,
    },
    /// The merge's record went, as with its workspace.
    Gone(Failure),
}

/// The merge `id`, while it runs.
pub(super) fn recorded(state: &State, id: OperationId) -> Result<Option<Merging>> {
    (operation_kinds::get::<SpaceOperations>(state, id))
        .filter(|operation| operation.kind == SpaceOperationKind::Merge)
        .map(Merging::read)
        .transpose()
}

/// Every merge that runs, oldest first.
pub(super) fn all(state: &State) -> Result<Vec<Merging>> {
    let kind = SpaceOperationKind::Merge;
    (operation_kinds::of_kind::<SpaceOperations>(state, kind).into_iter())
        .map(Merging::read)
        .collect()
}

/// The workspaces whose merges planned a push of the default branch of the
/// repository `repository` and have not ended. The merge execution releases
/// the Git gate before its merge records `Pushing`, so a planned merge
/// counts as well.
pub(crate) fn pending_pushes_in(state: &State, repository: &RepositoryId) -> Result<Vec<SpaceId>> {
    let merges = all(state)?.into_iter().filter(|merging| {
        let planned = merging.record.planned.as_ref();
        planned.is_some_and(|planned| {
            planned.push.is_some() && planned.default_refresh.repository_id == *repository
        })
    });
    Ok(merges.map(|merging| merging.workspace).collect())
}

/// The merge that callers follow as the operation `operation`.
fn of_operation(state: &State, operation: &str) -> Result<Option<Merging>> {
    for merging in all(state)? {
        if merging.operation()? == Some(operation) {
            return Ok(Some(merging));
        }
    }
    Ok(None)
}

/// The merge the worker `worker` carries out.
pub(super) fn of_worker(state: &State, worker: &str) -> Result<Merging> {
    let mut merges = all(state)?.into_iter();
    merges
        .find(|merging| decide::carries(&merging.record, worker))
        .with_context(|| format!("worker {worker} carries out no merge"))
}

/// Record the merge of `record` in `workspace`, claimed by this daemon run
/// under `claim` in the same write, so that restart recovery never finds
/// it unclaimed while it starts.
pub(super) fn begin(
    tx: &Write<'_>,
    workspace: &SpaceId,
    record: MergeRecord,
    claim: ClaimId,
) -> Result<Merging> {
    let (kind, state) = (SpaceOperationKind::Merge, decide::FIRST);
    let stored = SpaceOperation::Merge(Box::new(record.clone()));
    let id = SpaceOperations::start(tx, workspace, kind, state, stored);
    SpaceOperations::claim(tx, id, claim.into())?;
    Ok(Merging {
        id,
        workspace: workspace.clone(),
        state,
        record,
        claim: Some(claim),
    })
}

/// Recover the merge `id`, which an earlier daemon run left, from what
/// `facts` show of its repository, and claim it under `claim` where it
/// goes on. Leaves one that is gone, or that this run claimed already.
pub(super) fn restart(
    tx: &Write<'_>,
    id: OperationId,
    claim: ClaimId,
    facts: &decide::Facts,
) -> Result<Option<Applied>> {
    let cut_off = recorded(&tx.state(), id)?.filter(|merging| merging.claim.is_none());
    let Some(cut_off) = cut_off else {
        return Ok(None);
    };
    let (_, applied) = change(tx, &cut_off, &Event::Restarted(facts))?;
    Ok(Some(match applied {
        Applied::Ended(ending) => Applied::Ended(ending),
        Applied::Stands(resumed) => {
            SpaceOperations::claim(tx, id, claim.into())?;
            Applied::Stands(Box::new(Merging {
                claim: Some(claim),
                ..*resumed
            }))
        }
    }))
}

/// Record the worker operation `worker`, reserved under `claim`, as the one
/// that carries out the merge `id`, which that claim holds.
pub fn assign(tx: &Write<'_>, id: OperationId, claim: ClaimId, worker: &str) -> Result<()> {
    let mut record = claimed(&tx.state(), id, claim)?.record;
    ensure!(record.worker.is_none(), "merge {id} already has a worker");
    record.worker = Some(worker.to_owned());
    SpaceOperations::rewrite(tx, id, SpaceOperation::Merge(Box::new(record)))
}

/// The merge `id`, which `claim` carries out.
fn claimed(state: &State, id: OperationId, claim: ClaimId) -> Result<Merging> {
    let merging = recorded(state, id)?.with_context(|| format!("no merge {id} runs"))?;
    ensure!(
        merging.claim == Some(claim),
        "the worker does not hold the claim for merge {id}"
    );
    Ok(merging)
}

/// The merge `id`, which the worker of `binding` carries out. Refuses a
/// worker that a replacement took over from.
pub(super) fn bound(state: &State, id: OperationId, binding: &Binding) -> Result<Merging> {
    let merging = claimed(state, id, binding.claim)?;
    ensure!(
        decide::carries(&merging.record, &binding.worker),
        "worker {} no longer carries out merge {id}",
        binding.worker
    );
    Ok(merging)
}

/// Record `next` as the worker that carries out the merge `id` in place of
/// the worker of `previous`.
pub(super) fn replace(
    tx: &Write<'_>,
    id: OperationId,
    previous: &Binding,
    next: &str,
) -> Result<()> {
    let mut record = bound(&tx.state(), id, previous)?.record;
    record.worker = Some(next.to_owned());
    SpaceOperations::rewrite(tx, id, SpaceOperation::Merge(Box::new(record)))
}

/// Decide what `event` from the worker `worker` changes of the merge it
/// carries out, as `facts` show its repository, record it, and return what
/// the worker does next. Refuses a worker no merge records as its current
/// one.
pub(super) fn report(
    tx: &Write<'_>,
    worker: &str,
    event: &MergeEvent,
    facts: &decide::Facts,
) -> Result<Reported> {
    let merging = of_worker(&tx.state(), worker)?;
    let claim = (merging.claim)
        .with_context(|| format!("no daemon run carries out merge {}", merging.id))?;
    let (decision, applied) = change(tx, &merging, &Event::Worker(event, facts))?;
    let reply = match applied {
        Applied::Ended(ending) => Reply::Ended {
            record: Box::new(decision.record.unwrap_or(merging.record.clone())),
            ending,
        },
        Applied::Stands(merging) => Reply::Step {
            action: action(&tx.state(), &merging)?,
            advanced: matches!(decision.next, Next::Move(_)),
        },
    };
    Ok(Reported {
        binding: Binding {
            claim,
            worker: worker.to_owned(),
        },
        workspace: merging.workspace,
        reply,
    })
}

/// Record that the merge execution of the worker `worker` set out to merge
/// `plan` in the workspace `workspace`, which must be the one its merge
/// merges.
pub(super) fn plan(
    tx: &Write<'_>,
    worker: &str,
    workspace: &SpaceId,
    plan: &PlannedMerge,
) -> Result<()> {
    let merging = of_worker(&tx.state(), worker)?;
    ensure!(
        merging.workspace == *workspace,
        "worker {worker} merges workspace {}, not {workspace}",
        merging.workspace
    );
    change(tx, &merging, &Event::Planned(plan)).map(drop)
}

/// The step the worker of `merging` takes, from the repository of its
/// workspace's worktree.
fn action(state: &State, merging: &Merging) -> Result<MergeAction> {
    let workspace = shoal_store::spaces::find_workspace(state, &merging.workspace)?
        .with_context(|| format!("the merged workspace {} is gone", merging.workspace))?;
    decide::action(merging.state, &merging.record, &workspace.path)
}

/// Decide how the merge `id` goes on without the worker of `lost`, from
/// what `facts` show of its repository, and record it. A merge whose
/// record is gone ended.
pub(super) fn recover(
    tx: &Write<'_>,
    id: OperationId,
    lost: &Binding,
    facts: &decide::Facts,
) -> Result<Recovered> {
    if recorded(&tx.state(), id)?.is_none() {
        let message = format!("merge {id} ended without its worker");
        return Ok(Recovered::Gone(Failure::Failed { message }));
    }
    let merging = bound(&tx.state(), id, lost)?;
    let (decision, applied) = change(tx, &merging, &Event::Lost(facts))?;
    Ok(match (applied, decision.next) {
        (Applied::Ended(ending), _) => Recovered::Ended {
            record: Box::new(decision.record.unwrap_or(merging.record)),
            ending,
        },
        (Applied::Stands(_), Next::Move(_)) => Recovered::Advanced,
        (Applied::Stands(_), _) => Recovered::Repeats,
    })
}

/// Cancel the merge that callers follow as the operation `operation`;
/// `None` when no merge is followed as it. Whether the worker's step is
/// interrupted otherwise.
pub(super) fn cancel(tx: &Write<'_>, operation: &str) -> Result<Option<bool>> {
    let Some(merging) = of_operation(&tx.state(), operation)? else {
        return Ok(None);
    };
    let (decision, _) = change(tx, &merging, &Event::Cancel)?;
    Ok(Some(decision.interrupt))
}

/// Forget the merge `id`, whose worker never started.
pub(super) fn forget(tx: &Write<'_>, id: OperationId) {
    SpaceOperations::finish(tx, id);
}

/// Decide what `event` changes of `merging`, record it, and return the
/// decision with what it left.
fn change(tx: &Write<'_>, merging: &Merging, event: &Event<'_>) -> Result<(Decision, Applied)> {
    let decision = decide::decide(merging.state, &merging.record, event)?;
    let applied = apply(tx, merging, decision.clone())?;
    Ok((decision, applied))
}

/// Record what `decision` changed of `merging`, forgetting a merge that
/// ended.
fn apply(tx: &Write<'_>, merging: &Merging, decision: Decision) -> Result<Applied> {
    let id = merging.id;
    let state = match decision.next {
        Next::End(ending) => {
            SpaceOperations::finish(tx, id);
            return Ok(Applied::Ended(ending));
        }
        Next::Stay => merging.state,
        Next::Move(to) => {
            let moved = MergeSteps::transition(tx, &id, &[merging.state], to)?;
            ensure!(
                moved == Transition::Moved,
                "merge {id} changed while its decision was recorded"
            );
            to
        }
    };
    let record = match decision.record {
        Some(record) => {
            let stored = SpaceOperation::Merge(Box::new(record.clone()));
            SpaceOperations::rewrite(tx, id, stored)?;
            record
        }
        None => merging.record.clone(),
    };
    Ok(Applied::Stands(Box::new(Merging {
        state,
        record,
        ..merging.clone()
    })))
}

#[cfg(test)]
mod tests;
