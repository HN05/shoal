//! A failure before a revert's commit removes its workspace, and one after
//! keeps the commit. A cancel removes the workspace until the PR starts to
//! open; from then on, the revert finishes.
use anyhow::{Context, Result, bail};
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::links::OpenOutcome;
use shoal_protocol::links::revert::{RevertAction, RevertEvent, RevertStep};
use shoal_selectors::Selector;

use super::record::{RevertRecord, RevertState};

#[derive(Debug, Clone, Copy)]
pub enum Event<'a> {
    /// Its worker reported what a step did, or that it began.
    Worker(&'a RevertEvent),
    Cancel,
    Lost {
        created: Option<&'a SpaceId>,
        opened: Option<&'a OpenOutcome>,
    },
    Restarted {
        created: Option<&'a SpaceId>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decision {
    pub next: Next,
    pub record: Option<RevertRecord>,
    /// Whether the worker is interrupted, as a cancel that undoes the
    /// revert stops the step under way.
    pub interrupt: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Next {
    Stay,
    Move(RevertState),
    /// It ended, and its operation is forgotten.
    End(Ending),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ending {
    /// Its PR opened or was proposed; `warning` says what failed after.
    Opened { warning: Option<String> },
    /// It failed, and left nothing behind.
    Failed { message: String },
    /// Its PR failed to open, and its workspace keeps the revert commit.
    Unopened { message: String },
    /// A cancel undid it.
    Cancelled,
}

impl Decision {
    fn stay() -> Self {
        Self {
            next: Next::Stay,
            record: None,
            interrupt: false,
        }
    }

    fn to(next: Next) -> Self {
        Self {
            next,
            record: None,
            interrupt: false,
        }
    }

    fn end(ending: Ending) -> Self {
        Self::to(Next::End(ending))
    }

    fn with(self, record: RevertRecord) -> Self {
        Self {
            record: Some(record),
            ..self
        }
    }
}

/// The state a revert begins in: the forge reverts where it can, and Git
/// otherwise.
pub fn first(record: &RevertRecord) -> RevertState {
    match record.git {
        Some(_) => RevertState::Creating,
        None => RevertState::Asking,
    }
}

/// How `event` changes the revert of `record` that stands at `state`.
pub fn decide(state: RevertState, record: &RevertRecord, event: &Event<'_>) -> Result<Decision> {
    match event {
        Event::Restarted { created } => {
            let restarted = RevertRecord {
                resumed: true,
                worker: None,
                ..record.clone()
            };
            Ok(recover(
                state,
                &restarted,
                *created,
                None,
                "the daemon restarted",
            ))
        }
        Event::Lost { created, opened } => Ok(recover(
            state,
            record,
            *created,
            *opened,
            "the worker exited",
        )),
        Event::Cancel => Ok(cancelled(state, record)),
        Event::Worker(event) => reported(state, record, event),
    }
}

fn recover(
    state: RevertState,
    record: &RevertRecord,
    created: Option<&SpaceId>,
    opened: Option<&OpenOutcome>,
    interruption: &str,
) -> Decision {
    match state {
        RevertState::Asking => {
            let message = format!(
                "{interruption} while the forge reverted {}. Check the forge for a revert it opened before you run shoal pr revert again",
                record.pr
            );
            Decision::end(Ending::Failed { message }).with(record.clone())
        }
        RevertState::Creating if let Some(workspace) = created => with_workspace(record, workspace),
        RevertState::Creating if record.cancelled => {
            Decision::end(Ending::Cancelled).with(record.clone())
        }
        RevertState::Opening if let Some(outcome) = opened => published(record, outcome),
        _ => Decision::stay().with(record.clone()),
    }
}

/// The revert of `record` once `workspace` exists: prepared next, or
/// removed where a cancel came first.
fn with_workspace(record: &RevertRecord, workspace: &SpaceId) -> Decision {
    let next = match record.cancelled {
        true => RevertState::Removing,
        false => RevertState::Preparing,
    };
    Decision::to(Next::Move(next)).with(RevertRecord {
        workspace: Some(workspace.clone()),
        ..record.clone()
    })
}

/// Before the PR opens, a cancel undoes the revert, once its workspace is
/// known; from then on, the revert finishes.
fn cancelled(state: RevertState, record: &RevertRecord) -> Decision {
    use RevertState::{Asking, Creating, Finishing, Opening, Preparing, Removing, Reverting};
    let record = RevertRecord {
        cancelled: true,
        ..record.clone()
    };
    match state {
        Asking | Opening | Finishing | Removing => Decision::stay(),
        Creating => Decision {
            interrupt: true,
            ..Decision::stay().with(record)
        },
        Preparing | Reverting => Decision {
            interrupt: true,
            ..Decision::to(Next::Move(Removing)).with(record)
        },
    }
}

/// How the worker's report of a step changes the revert. A step the revert
/// no longer waits for, as after a cancel removes the workspace, changes
/// nothing, and the worker takes the step the revert waits for.
fn reported(state: RevertState, record: &RevertRecord, event: &RevertEvent) -> Result<Decision> {
    use RevertState::{Asking, Creating, Finishing, Opening, Preparing, Removing, Reverting};
    let Some(step) = reported_step(state, event) else {
        return Ok(Decision::stay());
    };
    if step != step_of(state) {
        if state == Removing {
            return Ok(Decision::stay());
        }
        bail!(
            "the revert waits to {}, not for the result of its {step} step",
            step_of(state)
        );
    }
    Ok(match (state, event) {
        (_, RevertEvent::Failed { message, .. }) => failed(state, record, message),
        (Asking, RevertEvent::Opened { .. }) => Decision::end(Ending::Opened { warning: None }),
        (Creating, RevertEvent::Created { workspace }) => {
            anyhow::ensure!(
                record.git.as_ref().is_some_and(|git| git.id == *workspace),
                "the worker reported a workspace this revert did not reserve"
            );
            with_workspace(record, workspace)
        }
        (Preparing, RevertEvent::Prepared { start }) => {
            Decision::to(Next::Move(Reverting)).with(RevertRecord {
                start: Some(start.clone()),
                ..record.clone()
            })
        }
        (Reverting, RevertEvent::Reverted) => Decision::to(Next::Move(Opening)),
        (Opening, RevertEvent::Opened { outcome }) => published(record, outcome),
        (Finishing, RevertEvent::Finished) => Decision::end(Ending::Opened { warning: None }),
        (Removing, RevertEvent::Removed) => Decision::end(undone(record)),
        (state, event) => bail!("a revert {state} never takes {event:?}"),
    })
}

/// The step `event` reports on, where `state` reads it; none for a worker
/// that began.
fn reported_step(state: RevertState, event: &RevertEvent) -> Option<RevertStep> {
    Some(match event {
        RevertEvent::Begun => return None,
        RevertEvent::Created { .. } => RevertStep::Create,
        RevertEvent::Prepared { .. } => RevertStep::Prepare,
        RevertEvent::Reverted => RevertStep::Revert,
        RevertEvent::Opened { .. } if state == RevertState::Asking => RevertStep::Ask,
        RevertEvent::Opened { .. } => RevertStep::Open,
        RevertEvent::Finished => RevertStep::Finish,
        RevertEvent::Removed => RevertStep::Remove,
        RevertEvent::Failed { step, .. } => *step,
    })
}

/// The step the worker takes while the revert stands at `state`.
pub fn step_of(state: RevertState) -> RevertStep {
    match state {
        RevertState::Asking => RevertStep::Ask,
        RevertState::Creating => RevertStep::Create,
        RevertState::Preparing => RevertStep::Prepare,
        RevertState::Reverting => RevertStep::Revert,
        RevertState::Opening => RevertStep::Open,
        RevertState::Finishing => RevertStep::Finish,
        RevertState::Removing => RevertStep::Remove,
    }
}

/// A failure before the revert commit exists removes the workspace; one
/// after it keeps the workspace with its commit.
fn failed(state: RevertState, record: &RevertRecord, message: &str) -> Decision {
    use RevertState::{Asking, Creating, Finishing, Opening, Preparing, Removing, Reverting};
    let message = message.to_owned();
    match state {
        Asking => Decision::end(Ending::Failed { message }),
        Creating => created_or_not(record, message),
        Preparing | Reverting => Decision::to(Next::Move(Removing)).with(RevertRecord {
            failure: Some(message),
            ..record.clone()
        }),
        Opening => Decision::end(Ending::Unopened { message }),
        Finishing => Decision::end(Ending::Opened {
            warning: Some(format!("marking the workspace done failed: {message}")),
        }),
        Removing => Decision::end(Ending::Failed {
            message: format!(
                "{}; removing its workspace failed: {message}",
                undone_reason(record)
            ),
        }),
    }
}

/// A creation that failed may have recorded its workspace before it
/// failed, so the revert removes any workspace by the ID it recorded. A
/// cancel that came first makes the removal end the revert as cancelled.
fn created_or_not(record: &RevertRecord, message: String) -> Decision {
    let Some(git) = &record.git else {
        return Decision::end(Ending::Failed { message });
    };
    Decision::to(Next::Move(RevertState::Removing)).with(RevertRecord {
        workspace: Some(git.id.clone()),
        failure: (!record.cancelled).then_some(message),
        ..record.clone()
    })
}

fn published(record: &RevertRecord, outcome: &OpenOutcome) -> Decision {
    Decision::to(Next::Move(RevertState::Finishing)).with(RevertRecord {
        opened: Some(opened_line(outcome)),
        ..record.clone()
    })
}

/// What the PR opening left: the PR's URL, or the approval request that
/// proposes it.
fn opened_line(outcome: &OpenOutcome) -> String {
    match outcome {
        OpenOutcome::Opened(opened) => opened.item.url.to_string(),
        OpenOutcome::Proposed(proposed) => {
            format!("approval request {}", proposed.proposed.number.approval())
        }
    }
}

/// How a revert whose workspace is gone ended: as the step that failed
/// before, or else as cancelled.
fn undone(record: &RevertRecord) -> Ending {
    match &record.failure {
        Some(failure) => Ending::Failed {
            message: failure.clone(),
        },
        None => Ending::Cancelled,
    }
}

fn undone_reason(record: &RevertRecord) -> String {
    match &record.failure {
        Some(failure) => failure.clone(),
        None => "the revert was cancelled".to_owned(),
    }
}

/// The step the worker takes while the revert of `record` in the
/// repository `repository` stands at `state`.
pub fn action(
    state: RevertState,
    record: &RevertRecord,
    repository: &RepositoryId,
) -> Result<RevertAction> {
    let workspace = || {
        (record.workspace.clone()).with_context(|| format!("the revert {state} has no workspace"))
    };
    let git =
        || (record.git.as_ref()).with_context(|| format!("the revert {state} is the forge's"));
    Ok(match state {
        RevertState::Asking => RevertAction::Ask {
            space: record.from.clone(),
            pr: record.pr.clone(),
            options: record.options.clone(),
        },
        RevertState::Creating => {
            let git = git()?;
            RevertAction::Create {
                id: git.id.clone(),
                parent: record.from.clone(),
                repository: repository.clone(),
                name: git.name.clone(),
                base: git.base.clone(),
            }
        }
        RevertState::Preparing => RevertAction::Prepare {
            workspace: workspace()?,
            operation: None,
        },
        RevertState::Reverting => RevertAction::Revert {
            workspace: workspace()?,
            merged: git()?.merged.clone(),
            message: git()?.message.clone(),
            start: (record.start.clone()).context("the revert has no start commit")?,
        },
        RevertState::Opening => RevertAction::Open {
            workspace: workspace()?,
            options: record.options.clone(),
        },
        RevertState::Finishing => RevertAction::Finish {
            workspace: workspace()?,
        },
        RevertState::Removing => RevertAction::Remove {
            workspace: workspace()?,
        },
    })
}

pub enum RevertEnd {
    Opened { warning: Option<String> },
    Failed { message: String },
}

pub fn end(ending: Ending, number: Option<Selector>) -> RevertEnd {
    match ending {
        Ending::Opened { warning } => RevertEnd::Opened { warning },
        Ending::Failed { message } => RevertEnd::Failed { message },
        Ending::Unopened { message } => {
            let space = number.map_or_else(|| "the revert workspace".to_owned(), |n| n.to_string());
            RevertEnd::Failed {
                message: format!(
                    "{message}; workspace {space} keeps the revert commit, so run shoal pr open --workspace {space} to open its PR"
                ),
            }
        }
        Ending::Cancelled => RevertEnd::Failed {
            message: "the revert was cancelled before its PR opened".to_owned(),
        },
    }
}

#[cfg(test)]
mod tests;
