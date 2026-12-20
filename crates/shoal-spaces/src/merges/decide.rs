use std::path::Path;

use anyhow::{Context, Result, bail, ensure};
use shoal_protocol::model::MergedBranch;
use shoal_protocol::protocol::operations::merge::{MergeAction, MergeEvent, MergeStep};
use shoal_protocol::protocol::operations::{Ended, Failure, Outcome};

use super::record::{MergeRecord, MergeState, PlannedMerge};

#[derive(Debug, Clone, Copy)]
pub enum Event<'a> {
    /// The worker's report, with what the repository shows of a failed
    /// step, which may have had its effect before it failed.
    Worker(&'a MergeEvent, &'a Facts),
    /// The merge execution of the current worker set out to merge `plan`.
    Planned(&'a PlannedMerge),
    Cancel,
    /// The worker exited before the merge ended.
    Lost(&'a Facts),
    Restarted(&'a Facts),
}

/// What the repository shows of a merge whose worker went without
/// reporting its last step.
#[derive(Debug, Clone, Default)]
pub struct Facts {
    /// The merge the default branch holds, which the planned merge left
    /// there.
    pub landed: Option<MergedBranch>,
    /// The branch the merge pushes to holds the merged commit.
    pub published: bool,
}

#[derive(Debug, Clone)]
pub struct Decision {
    pub next: Next,
    pub record: Option<MergeRecord>,
    /// The worker's step stops, since the merge no longer wants it.
    pub interrupt: bool,
}

#[derive(Debug, Clone)]
pub enum Next {
    Stay,
    Move(MergeState),
    End(Ending),
}

#[derive(Debug, Clone)]
pub enum Ending {
    Merged(Box<MergedBranch>),
    Failed(Failure),
    Cancelled,
}

impl Decision {
    fn stay() -> Self {
        Self::to(Next::Stay)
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

    fn with(self, record: MergeRecord) -> Self {
        Self {
            record: Some(record),
            ..self
        }
    }
}

pub const FIRST: MergeState = MergeState::Merging;

pub fn decide(state: MergeState, record: &MergeRecord, event: &Event<'_>) -> Result<Decision> {
    match event {
        Event::Restarted(facts) => {
            let restarted = MergeRecord {
                resumed: true,
                worker: None,
                ..record.clone()
            };
            Ok(recover(state, restarted, facts))
        }
        Event::Lost(facts) => Ok(recover(state, record.clone(), facts)),
        Event::Cancel => Ok(cancelled(state, record)),
        Event::Planned(plan) => planned(state, record, plan),
        Event::Worker(event, facts) => reported(state, record, event, facts),
    }
}

/// Whether the merge takes the reports of the worker `worker`.
pub fn carries(record: &MergeRecord, worker: &str) -> bool {
    record.worker.as_deref() == Some(worker)
}

/// A merge the default branch holds goes on to its push, which is not
/// repeated once its branch holds the merge. Otherwise the next worker
/// repeats the step, unless a cancel came before the merge had its effect.
fn recover(state: MergeState, record: MergeRecord, facts: &Facts) -> Decision {
    match state {
        MergeState::Merging => match &facts.landed {
            Some(landed) => merged(record, landed),
            None if record.cancelled => Decision::end(Ending::Cancelled).with(record),
            None => Decision::stay().with(record),
        },
        MergeState::Pushing if facts.published => match pushed(&record) {
            Ok(merged) => Decision::end(Ending::Merged(Box::new(merged))).with(record),
            Err(error) => failed(record, &error),
        },
        MergeState::Pushing => Decision::stay().with(record),
    }
}

/// Until the default branch holds the merge, a cancel interrupts the merge
/// execution, whose rollback leaves the default branch as it was. From the
/// push on, the merge finishes.
fn cancelled(state: MergeState, record: &MergeRecord) -> Decision {
    match state {
        MergeState::Merging => Decision {
            interrupt: true,
            ..Decision::stay().with(MergeRecord {
                cancelled: true,
                ..record.clone()
            })
        },
        MergeState::Pushing => Decision::stay(),
    }
}

/// A merge that was cancelled plans nothing more, so its execution merges
/// nothing.
fn planned(state: MergeState, record: &MergeRecord, plan: &PlannedMerge) -> Result<Decision> {
    ensure!(
        state == MergeState::Merging,
        "the merge is {state}, so it plans no merge"
    );
    ensure!(!record.cancelled, "the merge was cancelled");
    Ok(Decision::stay().with(MergeRecord {
        planned: Some(plan.clone()),
        ..record.clone()
    }))
}

/// A failed step that had its effect goes on as one that succeeded.
fn reported(
    state: MergeState,
    record: &MergeRecord,
    event: &MergeEvent,
    facts: &Facts,
) -> Result<Decision> {
    use MergeState::{Merging, Pushing};
    Ok(match (state, event) {
        (_, MergeEvent::Begun) => Decision::stay(),
        (_, MergeEvent::Failed { step, .. }) if *step != step_of(state) => {
            bail!(
                "the merge waits to {}, not for its {step} step",
                step_of(state)
            )
        }
        (Merging, MergeEvent::Failed { .. }) if let Some(landed) = &facts.landed => {
            merged(record.clone(), landed)
        }
        (Merging, MergeEvent::Failed { .. }) if record.cancelled => {
            Decision::end(Ending::Cancelled)
        }
        (Merging, MergeEvent::Failed { failure, .. }) => {
            Decision::end(Ending::Failed(failure.clone()))
        }
        (Pushing, MergeEvent::Failed { .. }) if facts.published => match pushed(record) {
            Ok(merged) => Decision::end(Ending::Merged(Box::new(merged))),
            Err(error) => failed(record.clone(), &error),
        },
        (Pushing, MergeEvent::Failed { failure, .. }) => unpushed(record, failure),
        (Merging, MergeEvent::Merged { merged: landed }) => {
            ensure!(
                record.planned.is_some(),
                "the merge execution recorded no plan before it merged"
            );
            merged(record.clone(), landed)
        }
        (Pushing, MergeEvent::Pushed) => match pushed(record) {
            Ok(merged) => Decision::end(Ending::Merged(Box::new(merged))),
            Err(error) => failed(record.clone(), &error),
        },
        (state, _) => bail!(
            "the merge waits to {}, not for the result of another step",
            step_of(state)
        ),
    })
}

/// The default branch holds `landed`, which the merge then pushes where its
/// plan says.
fn merged(record: MergeRecord, landed: &MergedBranch) -> Decision {
    let pushes = record.push().is_some();
    let record = MergeRecord {
        merged: Some(landed.clone()),
        ..record
    };
    match pushes {
        true => Decision::to(Next::Move(MergeState::Pushing)).with(record),
        false => Decision::end(Ending::Merged(Box::new(landed.clone()))).with(record),
    }
}

/// The merge, once its push published it.
fn pushed(record: &MergeRecord) -> Result<MergedBranch> {
    let merged = (record.merged.clone()).context("the pushed merge recorded no merge")?;
    let push = record.push().context("the pushed merge recorded no push")?;
    Ok(MergedBranch {
        pushed_to: Some(push.remote.clone()),
        ..merged
    })
}

fn failed(record: MergeRecord, error: &anyhow::Error) -> Decision {
    let message = format!("{error:#}");
    Decision::end(Ending::Failed(Failure::Failed { message })).with(record)
}

/// A failed push leaves the merge on the local default branch, which the
/// failure names.
fn unpushed(record: &MergeRecord, failure: &Failure) -> Decision {
    let reason =
        (failure.message().map(str::to_owned)).unwrap_or_else(|| failure.code().to_string());
    let message = match (&record.merged, record.push()) {
        (Some(merged), Some(push)) => format!(
            "{} merged into {default} ({}), but pushing {default} to {} failed: {reason}",
            merged.branch,
            merged.commit,
            push.remote,
            default = merged.default_branch,
        ),
        _ => reason,
    };
    Decision::end(Ending::Failed(Failure::Failed { message }))
}

pub fn step_of(state: MergeState) -> MergeStep {
    match state {
        MergeState::Merging => MergeStep::Merge,
        MergeState::Pushing => MergeStep::Push,
    }
}

/// The step a worker takes in `state`, pushing from the repository of the
/// worktree at `path`.
pub fn action(state: MergeState, record: &MergeRecord, path: &Path) -> Result<MergeAction> {
    Ok(match state {
        MergeState::Merging => MergeAction::Merge,
        MergeState::Pushing => {
            let merged = (record.merged.as_ref()).context("the merge to push recorded no merge")?;
            let push = record
                .push()
                .context("the merge to push recorded no push")?;
            MergeAction::Push {
                path: path.to_owned(),
                push: push.clone(),
                commit: merged.commit.clone(),
            }
        }
    })
}

pub fn end(ending: Ending) -> Ended {
    match ending {
        Ending::Merged(merged) => Ended::Succeeded(Box::new(Outcome::Merged(*merged))),
        Ending::Failed(failure) => Ended::Failed(failure),
        Ending::Cancelled => Ended::Failed(Failure::Failed {
            message: "the merge was cancelled before it merged; the default branch is as it was"
                .to_owned(),
        }),
    }
}

#[cfg(test)]
mod tests;
