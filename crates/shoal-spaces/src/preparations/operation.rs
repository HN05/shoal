use anyhow::{Context, Result, bail, ensure};
use shoal_daemon_base::claims::ClaimId;
use shoal_daemon_base::operations::supervision::{Binding, worker_id};
use shoal_ids::space_ids::SpaceId;
use shoal_ids::worktree_ids::WorktreeId;
use shoal_protocol::executions::ExecutionKind;
use shoal_protocol::protocol::operations::Failure;
use shoal_protocol::protocol::operations::preparation::{PreparationAction, PreparationEvent};
use shoal_protocol::state::{SpaceOperationKind, WorkspaceState};
use shoal_store::operation_kinds;
use shoal_store::operations::OperationId;
use shoal_store::transitions::Transition;
use shoal_store::{State, Write};

use super::decide::{self, Decision, Ending, Event, Facts, Next};
use super::record::{PreparationRecord, PreparationState, PreparationSteps};
use crate::space_operations::{SpaceOperation, SpaceOperationRecord, SpaceOperations};
use crate::starts::waiting::records::StoredSteps;

/// A preparation as its operation records it.
#[derive(Debug, Clone)]
pub(super) struct Preparing {
    pub(super) id: OperationId,
    pub(super) workspace: SpaceId,
    pub(super) state: PreparationState,
    pub(super) record: PreparationRecord,
    /// The claim under which this daemon run carries it out; none for one
    /// a restart cut off.
    pub(super) claim: Option<ClaimId>,
}

impl Preparing {
    /// Refuses a state the kind lacks, and a record of another kind.
    fn read(operation: &SpaceOperationRecord) -> Result<Self> {
        let (id, kind) = (operation.id, operation.kind);
        let SpaceOperation::Preparation(record) = &operation.record else {
            bail!("the record of the {kind} operation {id} is no preparation's");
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

/// What a decision left of a preparation.
enum Applied {
    Stands(Box<Preparing>),
    Ended(Ending),
}

/// What a worker's report left of the preparation in `workspace` that the
/// worker of `binding` carries out.
pub(super) struct Reported {
    pub(super) binding: Binding,
    pub(super) workspace: SpaceId,
    /// The worktree its space writes that it prepares, if not its own.
    pub(super) worktree: Option<WorktreeId>,
    pub(super) reply: Reply,
}

#[derive(Debug)]
pub(super) enum Reply {
    /// The step the worker takes next, which the preparation `advanced` to
    /// unless it stood there already.
    Step {
        action: PreparationAction,
        advanced: bool,
    },
    Ended(Ending),
}

/// How a preparation goes on once its worker is lost.
#[derive(Debug)]
pub(super) enum Recovered {
    /// The next worker repeats the step it stands at.
    Repeats,
    /// The next worker takes the step it moved to.
    Advanced,
    Ended(Ending),
}

/// What a restart left of the preparation an earlier daemon run cut off.
#[derive(Debug)]
pub(super) enum Restarted {
    Resumed(Box<Preparing>),
    Ended(Ending),
}

/// The preparation `id`, while it runs.
fn recorded(state: &State, id: OperationId) -> Result<Option<Preparing>> {
    (operation_kinds::get::<SpaceOperations>(state, id))
        .filter(|operation| operation.kind == SpaceOperationKind::Preparation)
        .map(Preparing::read)
        .transpose()
}

/// Every preparation that runs, oldest first.
pub(super) fn all(state: &State) -> Result<Vec<Preparing>> {
    let kind = SpaceOperationKind::Preparation;
    (operation_kinds::of_kind::<SpaceOperations>(state, kind).into_iter())
        .map(Preparing::read)
        .collect()
}

/// The preparations of the workspace `workspace` that run.
pub(super) fn of_workspace(state: &State, workspace: &SpaceId) -> Result<Vec<Preparing>> {
    (operation_kinds::of_subject::<SpaceOperations>(state, workspace).into_iter())
        .filter(|operation| operation.kind == SpaceOperationKind::Preparation)
        .map(Preparing::read)
        .collect()
}

/// A request for the steps `steps` from an execution of the kind `asker`,
/// if it comes from one, in the worktree `worktree` the workspace's space
/// writes, else in the one it works in.
#[derive(Clone, Copy)]
pub(super) struct Asked<'a> {
    pub(super) steps: &'a StoredSteps,
    pub(super) asker: Option<ExecutionKind>,
    pub(super) worktree: Option<&'a WorktreeId>,
}

/// The preparations of `workspace` that still do everything `asked` wants,
/// in the worktree it asks for.
fn covering(state: &State, workspace: &SpaceId, asked: Asked<'_>) -> Result<Vec<Preparing>> {
    let Asked {
        steps,
        asker,
        worktree,
    } = asked;
    let mut recorded = of_workspace(state, workspace)?;
    recorded.retain(|running| {
        running.record.worktree.as_ref() == worktree
            && decide::covers(running.state, &running.record.steps, steps, asker)
    });
    Ok(recorded)
}

/// The operation of a preparation this daemon run carries out in
/// `workspace` that covers `asked`, which the request follows.
pub(super) fn covering_operation(
    state: &State,
    workspace: &SpaceId,
    asked: Asked<'_>,
) -> Result<Option<String>> {
    for running in covering(state, workspace, asked)? {
        if running.claim.is_some()
            && let Some(operation) = running.operation()?
        {
            return Ok(Some(operation.to_owned()));
        }
    }
    Ok(None)
}

/// The preparation that callers follow as the operation `operation`.
pub(super) fn of_operation(state: &State, operation: &str) -> Result<Option<Preparing>> {
    for preparing in all(state)? {
        if preparing.operation()? == Some(operation) {
            return Ok(Some(preparing));
        }
    }
    Ok(None)
}

/// Record the preparation of `record` in `workspace`, claimed by this
/// daemon run under `claim` in the same write, so that restart recovery
/// never finds it unclaimed while it starts. A request from `asker` that a
/// preparation a restart cut off covers resumes that one instead, as
/// `agent_taken` says of the workspace's agent.
pub(super) fn begin(
    tx: &Write<'_>,
    workspace: &SpaceId,
    record: PreparationRecord,
    (asker, agent_taken): (Option<ExecutionKind>, bool),
    claim: ClaimId,
) -> Result<Preparing> {
    let asked = Asked {
        steps: &record.steps,
        asker,
        worktree: record.worktree.as_ref(),
    };
    let cut_off = (covering(&tx.state(), workspace, asked)?.into_iter())
        .filter(|recorded| recorded.claim.is_none());
    for cut_off in cut_off {
        if let Some(Restarted::Resumed(resumed)) = restart(tx, cut_off.id, claim, agent_taken)? {
            return Ok(*resumed);
        }
    }
    let kind = SpaceOperationKind::Preparation;
    let state = PreparationState::Starting;
    let stored = SpaceOperation::Preparation(Box::new(record.clone()));
    let id = SpaceOperations::start(tx, workspace, kind, state, stored);
    SpaceOperations::claim(tx, id, claim.into())?;
    Ok(Preparing {
        id,
        workspace: workspace.clone(),
        state,
        record,
        claim: Some(claim),
    })
}

/// Recover the preparation `id`, which an earlier daemon run left, without
/// the worker of that run, as `agent_taken` says of the workspace's agent,
/// and claim it under `claim` where it goes on. Leaves one that is gone,
/// or that this run claimed already, as one that began meanwhile is.
pub(super) fn restart(
    tx: &Write<'_>,
    id: OperationId,
    claim: ClaimId,
    agent_taken: bool,
) -> Result<Option<Restarted>> {
    let cut_off = recorded(&tx.state(), id)?.filter(|preparing| preparing.claim.is_none());
    let Some(cut_off) = cut_off else {
        return Ok(None);
    };
    let (_, applied) = change(tx, &cut_off, &Event::Restarted { agent_taken })?;
    Ok(Some(match applied {
        Applied::Ended(ending) => Restarted::Ended(ending),
        Applied::Stands(resumed) => {
            SpaceOperations::claim(tx, id, claim.into())?;
            Restarted::Resumed(Box::new(Preparing {
                claim: Some(claim),
                ..*resumed
            }))
        }
    }))
}

/// Record the worker operation `worker`, reserved under `claim`, as the one
/// that carries out the preparation `id`, which that claim holds.
pub fn assign(tx: &Write<'_>, id: OperationId, claim: ClaimId, worker: &str) -> Result<()> {
    let mut record = claimed(&tx.state(), id, claim)?.record;
    ensure!(
        record.worker.is_none(),
        "preparation {id} already has a worker"
    );
    record.worker = Some(worker.to_owned());
    SpaceOperations::rewrite(tx, id, SpaceOperation::Preparation(Box::new(record)))
}

/// The preparation `id`, which `claim` carries out.
fn claimed(state: &State, id: OperationId, claim: ClaimId) -> Result<Preparing> {
    let preparing = recorded(state, id)?.with_context(|| format!("no preparation {id} runs"))?;
    ensure!(
        preparing.claim == Some(claim),
        "the worker does not hold the claim for preparation {id}"
    );
    Ok(preparing)
}

/// The preparation `id`, which the worker of `binding` carries out.
/// Refuses a worker that a replacement took over from.
fn bound(state: &State, id: OperationId, binding: &Binding) -> Result<Preparing> {
    let preparing = claimed(state, id, binding.claim)?;
    ensure!(
        decide::carries(&preparing.record, &binding.worker),
        "worker {} no longer carries out preparation {id}",
        binding.worker
    );
    Ok(preparing)
}

/// Record `next` as the worker that carries out the preparation `id` in
/// place of the worker of `previous`.
pub(super) fn replace(
    tx: &Write<'_>,
    id: OperationId,
    previous: &Binding,
    next: &str,
) -> Result<()> {
    let mut record = bound(&tx.state(), id, previous)?.record;
    record.worker = Some(next.to_owned());
    SpaceOperations::rewrite(tx, id, SpaceOperation::Preparation(Box::new(record)))
}

/// Decide what `event` from the worker `worker` changes of the preparation
/// it carries out, record it, and return what the worker does next.
/// Refuses a worker no preparation records as its current one, such as one
/// a replacement took over from or one an earlier daemon run started.
pub(super) fn report(tx: &Write<'_>, worker: &str, event: &PreparationEvent) -> Result<Reported> {
    let mut preparations = all(&tx.state())?.into_iter();
    let preparing = preparations
        .find(|preparing| decide::carries(&preparing.record, worker))
        .with_context(|| format!("worker {worker} carries out no preparation"))?;
    let claim = (preparing.claim)
        .with_context(|| format!("no daemon run carries out preparation {}", preparing.id))?;
    let (decision, applied) = change(tx, &preparing, &Event::Worker(event))?;
    let reply = match applied {
        Applied::Ended(ending) => Reply::Ended(ending),
        Applied::Stands(preparing) => Reply::Step {
            action: decide::action(preparing.state, &preparing.record)?,
            advanced: matches!(decision.next, Next::Move(_)),
        },
    };
    Ok(Reported {
        binding: Binding {
            claim,
            worker: worker.to_owned(),
        },
        workspace: preparing.workspace,
        worktree: preparing.record.worktree,
        reply,
    })
}

/// Decide how the preparation `id` goes on without the worker of `lost`,
/// as `agent_taken` says of the workspace's agent, and record it. A
/// preparation whose record is gone ended.
pub(super) fn recover(
    tx: &Write<'_>,
    id: OperationId,
    lost: &Binding,
    agent_taken: bool,
) -> Result<Recovered> {
    if recorded(&tx.state(), id)?.is_none() {
        let message = format!("preparation {id} ended without its worker");
        return Ok(Recovered::Ended(Ending::Failed(Failure::Failed {
            message,
        })));
    }
    let preparing = bound(&tx.state(), id, lost)?;
    let (decision, applied) = change(tx, &preparing, &Event::Lost { agent_taken })?;
    Ok(match (applied, decision.next) {
        (Applied::Ended(ending), _) => Recovered::Ended(ending),
        (Applied::Stands(_), Next::Move(_)) => Recovered::Advanced,
        (Applied::Stands(_), _) => Recovered::Repeats,
    })
}

/// Cancel the preparation that callers follow as the operation
/// `operation`; `None` when no preparation is followed as it. Whether the
/// worker's step is interrupted otherwise.
pub(super) fn cancel(tx: &Write<'_>, operation: &str) -> Result<Option<bool>> {
    let Some(preparing) = of_operation(&tx.state(), operation)? else {
        return Ok(None);
    };
    let (decision, _) = change(tx, &preparing, &Event::Cancel)?;
    Ok(Some(decision.interrupt))
}

/// Forget the preparation `id`, whose worker never started.
pub(super) fn forget(tx: &Write<'_>, id: OperationId) {
    SpaceOperations::finish(tx, id);
}

/// Decide what `event` changes of `preparing`, record it, and return the
/// decision with what it left.
fn change(tx: &Write<'_>, preparing: &Preparing, event: &Event<'_>) -> Result<(Decision, Applied)> {
    let facts = facts(&tx.state(), preparing)?;
    let decision = decide::decide(preparing.state, &preparing.record, event, facts)?;
    let applied = apply(tx, preparing, decision.clone())?;
    Ok((decision, applied))
}

/// What the record of the worktree `preparing` prepares says to a decision;
/// none once the worktree, or the space that reaches it, is gone.
fn facts(state: &State, preparing: &Preparing) -> Result<Option<Facts>> {
    let space = &preparing.workspace;
    let recorded = match &preparing.record.worktree {
        Some(worktree) => shoal_store::spaces::find_workspace_in(state, space, worktree)?,
        None => shoal_store::spaces::find_workspace(state, space)?,
    };
    Ok(recorded.map(|recorded| Facts {
        pending: recorded.checkout.is_pending(),
        ready: recorded.state == WorkspaceState::Ready,
    }))
}

/// Record what `decision` changed of `preparing`, forgetting a preparation
/// that ended.
fn apply(tx: &Write<'_>, preparing: &Preparing, decision: Decision) -> Result<Applied> {
    let id = preparing.id;
    let state = match decision.next {
        Next::End(ending) => {
            SpaceOperations::finish(tx, id);
            return Ok(Applied::Ended(ending));
        }
        Next::Stay => preparing.state,
        Next::Move(to) => {
            let moved = PreparationSteps::transition(tx, &id, &[preparing.state], to)?;
            ensure!(
                moved == Transition::Moved,
                "preparation {id} changed while its decision was recorded"
            );
            to
        }
    };
    let record = match decision.record {
        Some(record) => {
            let stored = SpaceOperation::Preparation(Box::new(record.clone()));
            SpaceOperations::rewrite(tx, id, stored)?;
            record
        }
        None => preparing.record.clone(),
    };
    Ok(Applied::Stands(Box::new(Preparing {
        state,
        record,
        ..preparing.clone()
    })))
}

#[cfg(test)]
mod tests;
