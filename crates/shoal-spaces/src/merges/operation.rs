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

#[derive(Debug, Clone)]
pub(super) struct Merging {
    pub(super) id: OperationId,
    pub(super) workspace: SpaceId,
    pub(super) state: MergeState,
    pub(super) record: MergeRecord,
    pub(super) claim: Option<ClaimId>,
}

impl Merging {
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

    fn operation(&self) -> Result<Option<&str>> {
        let worker = self.record.worker.as_deref();
        worker.map(|worker| Ok(worker_id(worker)?.0)).transpose()
    }
}

pub(super) enum Applied {
    Stands(Box<Merging>),
    Ended(Ending),
}

pub(super) struct Reported {
    pub(super) binding: Binding,
    pub(super) workspace: SpaceId,
    pub(super) reply: Reply,
}

#[derive(Debug)]
pub(super) enum Reply {
    Step {
        action: MergeAction,
        advanced: bool,
    },
    Ended {
        record: Box<MergeRecord>,
        ending: Ending,
    },
}

#[derive(Debug)]
pub(super) enum Recovered {
    Repeats,
    Advanced,
    Ended {
        record: Box<MergeRecord>,
        ending: Ending,
    },
    Gone(Failure),
}

pub(super) fn recorded(state: &State, id: OperationId) -> Result<Option<Merging>> {
    (operation_kinds::get::<SpaceOperations>(state, id))
        .filter(|operation| operation.kind == SpaceOperationKind::Merge)
        .map(Merging::read)
        .transpose()
}

pub(super) fn all(state: &State) -> Result<Vec<Merging>> {
    let kind = SpaceOperationKind::Merge;
    (operation_kinds::of_kind::<SpaceOperations>(state, kind).into_iter())
        .map(Merging::read)
        .collect()
}

/// The merge execution releases the Git gate before its merge records
/// `Pushing`, so a planned merge counts as well.
pub(crate) fn pending_pushes_in(state: &State, repository: &RepositoryId) -> Result<Vec<SpaceId>> {
    let merges = all(state)?.into_iter().filter(|merging| {
        let planned = merging.record.planned.as_ref();
        planned.is_some_and(|planned| {
            planned.push.is_some() && planned.default_refresh.repository_id == *repository
        })
    });
    Ok(merges.map(|merging| merging.workspace).collect())
}

fn of_operation(state: &State, operation: &str) -> Result<Option<Merging>> {
    for merging in all(state)? {
        if merging.operation()? == Some(operation) {
            return Ok(Some(merging));
        }
    }
    Ok(None)
}

pub(super) fn of_worker(state: &State, worker: &str) -> Result<Merging> {
    let mut merges = all(state)?.into_iter();
    merges
        .find(|merging| decide::carries(&merging.record, worker))
        .with_context(|| format!("worker {worker} carries out no merge"))
}

/// Claimed in the same write, so that restart recovery never finds it unclaimed
/// while it starts.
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

pub fn assign(tx: &Write<'_>, id: OperationId, claim: ClaimId, worker: &str) -> Result<()> {
    let mut record = claimed(&tx.state(), id, claim)?.record;
    ensure!(record.worker.is_none(), "merge {id} already has a worker");
    record.worker = Some(worker.to_owned());
    SpaceOperations::rewrite(tx, id, SpaceOperation::Merge(Box::new(record)))
}

fn claimed(state: &State, id: OperationId, claim: ClaimId) -> Result<Merging> {
    let merging = recorded(state, id)?.with_context(|| format!("no merge {id} runs"))?;
    ensure!(
        merging.claim == Some(claim),
        "the worker does not hold the claim for merge {id}"
    );
    Ok(merging)
}

pub(super) fn bound(state: &State, id: OperationId, binding: &Binding) -> Result<Merging> {
    let merging = claimed(state, id, binding.claim)?;
    ensure!(
        decide::carries(&merging.record, &binding.worker),
        "worker {} no longer carries out merge {id}",
        binding.worker
    );
    Ok(merging)
}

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

fn action(state: &State, merging: &Merging) -> Result<MergeAction> {
    let workspace = shoal_store::spaces::find_workspace(state, &merging.workspace)?
        .with_context(|| format!("the merged workspace {} is gone", merging.workspace))?;
    decide::action(merging.state, &merging.record, &workspace.path)
}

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

pub(super) fn cancel(tx: &Write<'_>, operation: &str) -> Result<Option<bool>> {
    let Some(merging) = of_operation(&tx.state(), operation)? else {
        return Ok(None);
    };
    let (decision, _) = change(tx, &merging, &Event::Cancel)?;
    Ok(Some(decision.interrupt))
}

pub(super) fn forget(tx: &Write<'_>, id: OperationId) {
    SpaceOperations::finish(tx, id);
}

fn change(tx: &Write<'_>, merging: &Merging, event: &Event<'_>) -> Result<(Decision, Applied)> {
    let decision = decide::decide(merging.state, &merging.record, event)?;
    let applied = apply(tx, merging, decision.clone())?;
    Ok((decision, applied))
}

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
