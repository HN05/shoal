use anyhow::{Context, Result, bail, ensure};
use shoal_daemon_base::claims::ClaimId;
use shoal_daemon_base::operations::supervision::{Binding, worker_id};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::state::SpaceOperationKind;
use shoal_store::operation_kinds;
use shoal_store::operations::OperationId;
use shoal_store::transitions::Transition;
use shoal_store::{State, Write};

use super::decide::{self, Decision, Event, Next};
use super::record::{UnmergeRecord, UnmergeState, UnmergeSteps};
use crate::space_operations::{SpaceOperation, SpaceOperationRecord, SpaceOperations};

#[derive(Debug, Clone)]
pub(super) struct Unmerging {
    pub(super) id: OperationId,
    pub(super) workspace: SpaceId,
    pub(super) state: UnmergeState,
    pub(super) record: UnmergeRecord,
    pub(super) claim: Option<ClaimId>,
}

impl Unmerging {
    fn read(operation: &SpaceOperationRecord) -> Result<Self> {
        let (id, kind) = (operation.id, operation.kind);
        let SpaceOperation::Unmerge(record) = &operation.record else {
            bail!("the record of the {kind} operation {id} is no unmerge's");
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

#[derive(Debug)]
pub(super) enum Applied {
    Stands(Box<Unmerging>),
    Ended {
        record: Box<UnmergeRecord>,
        workspace: SpaceId,
        ending: decide::Ending,
    },
}

pub(super) fn recorded(state: &State, id: OperationId) -> Result<Option<Unmerging>> {
    (operation_kinds::get::<SpaceOperations>(state, id))
        .filter(|operation| operation.kind == SpaceOperationKind::Unmerge)
        .map(Unmerging::read)
        .transpose()
}

pub(super) fn all(state: &State) -> Result<Vec<Unmerging>> {
    let kind = SpaceOperationKind::Unmerge;
    (operation_kinds::of_kind::<SpaceOperations>(state, kind).into_iter())
        .map(Unmerging::read)
        .collect()
}

/// Claimed in the same write, so that restart recovery never finds it unclaimed
/// while it starts.
pub(super) fn begin(
    tx: &Write<'_>,
    workspace: &SpaceId,
    record: UnmergeRecord,
    claim: ClaimId,
) -> Result<OperationId> {
    let (kind, state) = (SpaceOperationKind::Unmerge, UnmergeState::Starting);
    let stored = SpaceOperation::Unmerge(Box::new(record));
    let id = SpaceOperations::start(tx, workspace, kind, state, stored);
    SpaceOperations::claim(tx, id, claim.into())?;
    Ok(id)
}

pub(super) fn restart(
    tx: &Write<'_>,
    id: OperationId,
    claim: ClaimId,
    default: Option<&shoal_refs::CommitId>,
) -> Result<Option<Applied>> {
    let cut_off = recorded(&tx.state(), id)?.filter(|unmerging| unmerging.claim.is_none());
    let Some(cut_off) = cut_off else {
        return Ok(None);
    };
    let (_, applied) = change(tx, &cut_off, &Event::Restarted { default })?;
    if let Applied::Stands(_) = &applied {
        SpaceOperations::claim(tx, id, claim.into())?;
    }
    Ok(Some(match applied {
        Applied::Stands(resumed) => Applied::Stands(Box::new(Unmerging {
            claim: Some(claim),
            ..*resumed
        })),
        ended => ended,
    }))
}

pub fn assign(tx: &Write<'_>, id: OperationId, claim: ClaimId, worker: &str) -> Result<()> {
    let mut record = claimed(&tx.state(), id, claim)?.record;
    ensure!(record.worker.is_none(), "unmerge {id} already has a worker");
    record.worker = Some(worker.to_owned());
    SpaceOperations::rewrite(tx, id, SpaceOperation::Unmerge(Box::new(record)))
}

fn claimed(state: &State, id: OperationId, claim: ClaimId) -> Result<Unmerging> {
    let unmerging = recorded(state, id)?.with_context(|| format!("no unmerge {id} runs"))?;
    ensure!(
        unmerging.claim == Some(claim),
        "the worker does not hold the claim for unmerge {id}"
    );
    Ok(unmerging)
}

pub(super) fn bound(state: &State, id: OperationId, binding: &Binding) -> Result<Unmerging> {
    let unmerging = claimed(state, id, binding.claim)?;
    ensure!(
        decide::carries(&unmerging.record, &binding.worker),
        "worker {} no longer carries out unmerge {id}",
        binding.worker
    );
    Ok(unmerging)
}

pub(super) fn of_worker(state: &State, worker: &str) -> Result<(Unmerging, Binding)> {
    let unmerging = (all(state)?.into_iter())
        .find(|unmerging| decide::carries(&unmerging.record, worker))
        .with_context(|| format!("worker {worker} carries out no unmerge"))?;
    let claim = (unmerging.claim)
        .with_context(|| format!("no daemon run carries out unmerge {}", unmerging.id))?;
    let binding = Binding {
        claim,
        worker: worker.to_owned(),
    };
    Ok((unmerging, binding))
}

pub(super) fn replace(
    tx: &Write<'_>,
    id: OperationId,
    previous: &Binding,
    next: &str,
) -> Result<()> {
    let mut record = bound(&tx.state(), id, previous)?.record;
    record.worker = Some(next.to_owned());
    SpaceOperations::rewrite(tx, id, SpaceOperation::Unmerge(Box::new(record)))
}

pub(super) fn step(
    tx: &Write<'_>,
    id: OperationId,
    binding: &Binding,
    event: &Event<'_>,
) -> Result<(Decision, Applied)> {
    let unmerging = bound(&tx.state(), id, binding)?;
    change(tx, &unmerging, event)
}

pub(super) fn cancel(tx: &Write<'_>, operation: &str) -> Result<Option<bool>> {
    let mut unmerges = all(&tx.state())?.into_iter();
    let Some(unmerging) = unmerges.find(|unmerging| {
        unmerging
            .operation()
            .is_ok_and(|followed| followed == Some(operation))
    }) else {
        return Ok(None);
    };
    let (_, applied) = change(tx, &unmerging, &Event::Cancel)?;
    Ok(Some(match applied {
        Applied::Stands(cancelled) => cancelled.record.cancelled,
        Applied::Ended { .. } => true,
    }))
}

pub(super) fn forget(tx: &Write<'_>, id: OperationId) {
    SpaceOperations::finish(tx, id);
}

fn change(tx: &Write<'_>, unmerging: &Unmerging, event: &Event<'_>) -> Result<(Decision, Applied)> {
    let decision = decide::decide(unmerging.state, &unmerging.record, event)?;
    let applied = apply(tx, unmerging, decision.clone())?;
    Ok((decision, applied))
}

fn apply(tx: &Write<'_>, unmerging: &Unmerging, decision: Decision) -> Result<Applied> {
    let id = unmerging.id;
    let record = decision.record.unwrap_or_else(|| unmerging.record.clone());
    let state = match decision.next {
        Next::End(ending) => {
            SpaceOperations::finish(tx, id);
            return Ok(Applied::Ended {
                record: Box::new(record),
                workspace: unmerging.workspace.clone(),
                ending,
            });
        }
        Next::Stay => unmerging.state,
        Next::Move(to) => {
            let moved = UnmergeSteps::transition(tx, &id, &[unmerging.state], to)?;
            ensure!(
                moved == Transition::Moved,
                "unmerge {id} changed while its decision was recorded"
            );
            to
        }
    };
    if record != unmerging.record {
        SpaceOperations::rewrite(tx, id, SpaceOperation::Unmerge(Box::new(record.clone())))?;
    }
    Ok(Applied::Stands(Box::new(Unmerging {
        state,
        record,
        ..unmerging.clone()
    })))
}
