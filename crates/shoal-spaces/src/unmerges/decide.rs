use anyhow::{Result, bail};
use shoal_ids::space_ids::SpaceId;
use shoal_refs::CommitId;

use super::record::{UnmergeRecord, UnmergeState};
use crate::model::Unmerged;

#[derive(Debug, Clone, Copy)]
pub enum Event<'a> {
    Take,
    Took(&'a Took),
    Cancel,
    Restarted { default: Option<&'a CommitId> },
    Lost { default: Option<&'a CommitId> },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Took {
    Replayed { target: CommitId, replayed: u64 },
    Moved,
    Finished,
    Failed { message: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decision {
    pub next: Next,
    pub record: Option<UnmergeRecord>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Next {
    Stay,
    Move(UnmergeState),
    End(Ending),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ending {
    Unmerged,
    Failed { message: String },
    Cancelled,
}

impl Decision {
    fn stay() -> Self {
        Self::to(Next::Stay)
    }

    fn to(next: Next) -> Self {
        Self { next, record: None }
    }

    fn end(ending: Ending) -> Self {
        Self::to(Next::End(ending))
    }

    fn with(self, record: UnmergeRecord) -> Self {
        Self {
            record: Some(record),
            ..self
        }
    }
}

pub fn begun(planned: super::record::PlannedUnmerge, scope: SpaceId) -> UnmergeRecord {
    UnmergeRecord {
        target: planned.latest().then(|| planned.previous.clone()),
        planned,
        replayed: 0,
        scope,
        worker: None,
        cancelled: false,
        resumed: false,
    }
}

pub fn decide(state: UnmergeState, record: &UnmergeRecord, event: &Event<'_>) -> Result<Decision> {
    match event {
        Event::Take => Ok(taken(state, record)),
        Event::Took(took) => reported(state, record, took),
        Event::Cancel => Ok(cancelled(state, record)),
        Event::Restarted { default } => {
            let resumed = UnmergeRecord {
                worker: None,
                resumed: true,
                ..record.clone()
            };
            let decision = recovered(state, &resumed, *default);
            Ok(Decision {
                record: decision.record.or(Some(resumed)),
                ..decision
            })
        }
        Event::Lost { default } => Ok(recovered(state, record, *default)),
    }
}

fn ends_cancelled(state: UnmergeState, record: &UnmergeRecord) -> bool {
    record.cancelled && matches!(state, UnmergeState::Starting | UnmergeState::Replaying)
}

fn taken(state: UnmergeState, record: &UnmergeRecord) -> Decision {
    if ends_cancelled(state, record) {
        return Decision::end(Ending::Cancelled);
    }
    match (state, record.planned.latest()) {
        (UnmergeState::Starting, true) => Decision::to(Next::Move(UnmergeState::Moving)),
        (UnmergeState::Starting, false) => Decision::to(Next::Move(UnmergeState::Replaying)),
        (UnmergeState::Replaying | UnmergeState::Moving | UnmergeState::Finishing, _) => {
            Decision::stay()
        }
    }
}

fn reported(state: UnmergeState, record: &UnmergeRecord, took: &Took) -> Result<Decision> {
    use UnmergeState::{Finishing, Moving, Replaying, Starting};
    Ok(match (state, took) {
        (Starting, _) => bail!("the unmerge has yet to take a step"),
        (_, Took::Failed { message }) => failed(state, record, message),
        (Replaying, Took::Replayed { .. }) if record.cancelled => Decision::end(Ending::Cancelled),
        (Replaying, Took::Replayed { target, replayed }) => {
            Decision::to(Next::Move(Moving)).with(UnmergeRecord {
                target: Some(target.clone()),
                replayed: *replayed,
                ..record.clone()
            })
        }
        (Moving, Took::Moved) => Decision::to(Next::Move(Finishing)),
        (Finishing, Took::Finished) => Decision::end(Ending::Unmerged),
        (state, took) => bail!("an unmerge {state} never takes {took:?}"),
    })
}

fn failed(state: UnmergeState, record: &UnmergeRecord, message: &str) -> Decision {
    let message = match state {
        UnmergeState::Finishing => format!(
            "{} no longer holds the merge of {}, but finishing the unmerge failed: {message}",
            record.planned.default_branch, record.planned.branch
        ),
        UnmergeState::Starting | UnmergeState::Replaying | UnmergeState::Moving => {
            message.to_owned()
        }
    };
    Decision::end(Ending::Failed { message })
}

fn cancelled(state: UnmergeState, record: &UnmergeRecord) -> Decision {
    match state {
        UnmergeState::Starting | UnmergeState::Replaying => Decision::stay().with(UnmergeRecord {
            cancelled: true,
            ..record.clone()
        }),
        UnmergeState::Moving | UnmergeState::Finishing => Decision::stay(),
    }
}

/// A move leaves the default branch at the tip the unmerge planned for or at
/// its target, and repeats from either, since the move step finishes a move
/// that took effect; anywhere else, something else moved the branch, and the
/// unmerge ends without undoing what it finds there.
fn recovered(state: UnmergeState, record: &UnmergeRecord, default: Option<&CommitId>) -> Decision {
    if ends_cancelled(state, record) {
        return Decision::end(Ending::Cancelled);
    }
    let moves_on = default == Some(&record.planned.tip)
        || (default.is_some() && default == record.target.as_ref());
    match state {
        UnmergeState::Moving if !moves_on => Decision::end(Ending::Failed {
            message: format!(
                "{} changed while the unmerge of {} was cut off, so the unmerge left it as it is; retry",
                record.planned.default_branch, record.planned.branch
            ),
        }),
        UnmergeState::Starting
        | UnmergeState::Replaying
        | UnmergeState::Moving
        | UnmergeState::Finishing => Decision::stay(),
    }
}

pub fn carries(record: &UnmergeRecord, worker: &str) -> bool {
    record.worker.as_deref() == Some(worker)
}

pub fn unmerged(workspace: SpaceId, record: &UnmergeRecord) -> Result<Unmerged> {
    let planned = &record.planned;
    let Some(commit) = record.target.clone() else {
        bail!(
            "the unmerge of {} finished without a target",
            planned.branch
        );
    };
    Ok(Unmerged {
        workspace_id: workspace,
        repository_id: planned.repository_id.clone(),
        branch: planned.branch.clone(),
        default_branch: planned.default_branch.clone(),
        source: planned.source.clone(),
        previous_commit: planned.tip.clone(),
        commit,
        replayed: record.replayed,
        branch_recreated: planned.branch_gone,
    })
}

pub fn cancellation(record: &UnmergeRecord) -> String {
    format!(
        "the unmerge was cancelled before it moved {}, so nothing changed",
        record.planned.default_branch
    )
}

#[cfg(test)]
mod tests;
