use anyhow::{Context, Result, bail, ensure};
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
        let LinkOperation::Revert(record) = &operation.record;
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

/// The revert whose worker is the operation `worker`.
pub(super) fn of_worker(state: &State, worker: &str) -> Result<Option<Revert>> {
    let mut reverts = all(state)?.into_iter();
    Ok(reverts.find(|revert| revert.record.worker.as_deref() == Some(worker)))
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

/// Record that the worker operation `worker` carries out the revert `id`,
/// unless the worker's first report recorded it already.
pub(super) fn assign(tx: &Write<'_>, id: OperationId, worker: &str) -> Result<()> {
    let revert = recorded(&tx.state(), id)?.with_context(|| format!("no revert {id} runs"))?;
    with_worker(tx, &revert, worker).map(drop)
}

/// `revert` carried out by the worker operation `worker`, which it records
/// where the revert has no worker yet. Refuses another worker, such as one
/// an earlier daemon run started, and any worker of a revert this run has
/// not claimed.
fn with_worker(tx: &Write<'_>, revert: &Revert, worker: &str) -> Result<Revert> {
    let id = revert.id;
    if let Some(recorded) = &revert.record.worker {
        ensure!(
            recorded == worker,
            "the revert {id} is carried out by operation {recorded}, not {worker}"
        );
        return Ok(revert.clone());
    }
    ensure!(revert.claimed, "no worker carries out the revert {id}");
    let record = RevertRecord {
        worker: Some(worker.to_owned()),
        ..revert.record.clone()
    };
    LinkOperations::rewrite(tx, id, LinkOperation::Revert(record.clone()))?;
    Ok(Revert {
        record,
        ..revert.clone()
    })
}

/// Decide what `event` from the worker `worker` changes of the revert `id`,
/// record it, and return what follows. Refuses a worker other than the one
/// the revert records, such as one an earlier daemon run started.
pub(super) fn step(
    tx: &Write<'_>,
    id: OperationId,
    worker: &str,
    event: &Event<'_>,
) -> Result<Stepped> {
    let revert = recorded(&tx.state(), id)?.with_context(|| format!("no revert {id} runs"))?;
    let revert = with_worker(tx, &revert, worker)?;
    let decision = decide::decide(revert.state, &revert.record, event)?;
    apply(tx, &revert, decision)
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
