use std::collections::BTreeMap;
use std::convert::Infallible;
use std::ops::ControlFlow::{self, Break, Continue};

use shoal_forge_types::ci::commit_status::StatusState;
use shoal_refs::CommitId;

use crate::merge_queue::snapshot::{
    CandidateInputs, OwnChecks, PrHead, PrState, QueuePr, RecordedPr, Replay, Settings, Snapshot,
    TipRecord,
};
use crate::merge_queue::step::{Batch, Removal, Step};
use crate::merge_queue::verify::{VerifiedTip, verify};

pub fn decide(snapshot: &Snapshot, settings: &Settings) -> Step {
    match next(snapshot, settings) {
        Break(step) => step,
        Continue(never) => match never {},
    }
}

fn next(snapshot: &Snapshot, settings: &Settings) -> ControlFlow<Step, Infallible> {
    let verified = verify(snapshot)?;
    if let Some(verified) = &verified
        && snapshot.record_landed
    {
        return finish_landing(verified, snapshot);
    }
    remove_first_unqueued(snapshot)?;
    if let Some(verified) = &verified
        && current(verified, snapshot)
    {
        return continue_batch(verified, snapshot, settings);
    }
    let batch = new_batch(snapshot, settings)?;
    let empty = snapshot.queue_branch.is_none() && snapshot.record.is_none();
    Break(match (batch, empty) {
        (Some(batch), true) => Step::Start(batch),
        (Some(batch), false) => Step::Replace(batch),
        (None, true) => Step::Wait,
        (None, false) => Step::DeleteQueueBranch,
    })
}

/// The PRs whose label counts, in the order their labels were added.
fn labelled(snapshot: &Snapshot) -> Vec<&QueuePr> {
    let mut labelled: Vec<_> = (snapshot.prs.iter())
        .filter_map(|pr| Some((pr.label.as_ref()?.added_at, pr)))
        .collect();
    labelled.sort_by_key(|(added_at, pr)| (*added_at, pr.number));
    labelled.into_iter().map(|(_, pr)| pr).collect()
}

fn queue(snapshot: &Snapshot) -> Vec<&QueuePr> {
    let mut queue = labelled(snapshot);
    queue.retain(|pr| pr.state == PrState::Open);
    queue
}

fn removal(pr: &QueuePr, snapshot: &Snapshot) -> Option<Removal> {
    let label = pr.label.as_ref()?;
    if pr.state == PrState::Closed {
        Some(Removal::Closed)
    } else if label.head.as_ref() != Some(&pr.head) {
        Some(Removal::HeadMoved)
    } else if pr.checks == OwnChecks::Failed {
        Some(Removal::OwnChecksFailed)
    } else if pr.draft {
        Some(Removal::Draft)
    } else if pr.base != snapshot.default_branch {
        Some(Removal::OtherBase)
    } else {
        None
    }
}

fn remove_first_unqueued(snapshot: &Snapshot) -> ControlFlow<Step> {
    for pr in labelled(snapshot) {
        if pr.state == PrState::Merged {
            return Break(Step::Unlabel { number: pr.number });
        }
        if let Some(reason) = removal(pr, snapshot) {
            return Break(Step::RemoveLabel {
                number: pr.number,
                reason,
            });
        }
    }
    Continue(())
}

/// A batch stays current while the queue branch holds it and nothing it
/// replays changed. A PR that is admitted later does not make it stale.
fn current(tip: &VerifiedTip<'_>, snapshot: &Snapshot) -> bool {
    let record = tip.record();
    let still_queued = |recorded: &RecordedPr| {
        snapshot.pr(recorded.number).is_some_and(|pr| {
            pr.state == PrState::Open
                && pr.label.is_some()
                && pr.head == recorded.head
                && removal(pr, snapshot).is_none()
        })
    };
    snapshot.queue_branch.as_ref() == Some(tip.commit())
        && record.base == snapshot.default_head
        && record.prs.iter().all(still_queued)
}

fn continue_batch(
    tip: &VerifiedTip<'_>,
    snapshot: &Snapshot,
    settings: &Settings,
) -> ControlFlow<Step, Infallible> {
    let record = tip.record();
    match verdict(tip.statuses(), &settings.checks) {
        Verdict::Passed => Break(Step::Land {
            base: record.base.clone(),
            tip: tip.commit().clone(),
        }),
        Verdict::Pending => Break(Step::Wait),
        Verdict::Failed => {
            let prs = record.inputs().prs;
            if let [only] = &prs[..] {
                return Break(Step::RemoveLabel {
                    number: only.number,
                    reason: Removal::CandidateFailed {
                        candidate: tip.commit().clone(),
                    },
                });
            }
            let front = &prs[..prs.len().div_ceil(2)];
            Break(Step::Replace(pick_batch(front, snapshot, settings)?))
        }
    }
}

fn new_batch(snapshot: &Snapshot, settings: &Settings) -> ControlFlow<Step, Option<Batch>> {
    let admitted: Vec<PrHead> = (queue(snapshot).into_iter())
        .filter(|pr| pr.checks == OwnChecks::Passed && pr.gates_hold)
        .take(settings.batch_size)
        .map(|pr| PrHead {
            number: pr.number,
            head: pr.head.clone(),
            message: pr.message.clone(),
        })
        .collect();
    if admitted.is_empty() {
        return Continue(None);
    }
    pick_batch(&admitted, snapshot, settings).map_continue(Some)
}

/// The candidate of the longest front part of `prs` that has not failed,
/// halving it after each failure.
fn pick_batch(
    prs: &[PrHead],
    snapshot: &Snapshot,
    settings: &Settings,
) -> ControlFlow<Step, Batch> {
    let mut count = prs.len();
    loop {
        let inputs = CandidateInputs {
            base: snapshot.default_head.clone(),
            method: settings.method,
            prs: prs[..count].to_vec(),
        };
        let Some(replay) = snapshot.replay(&inputs) else {
            return Break(Step::Build(inputs));
        };
        let (tip, lasts, statuses) = match replay {
            Replay::Built {
                tip,
                lasts,
                statuses,
            } => (tip, lasts, statuses),
            Replay::Conflicts { number } => {
                return Break(Step::RemoveLabel {
                    number: *number,
                    reason: Removal::Conflicts,
                });
            }
            Replay::ChangedOnBothSides {
                number,
                files,
                ahead,
            } => {
                return Break(Step::RemoveLabel {
                    number: *number,
                    reason: Removal::ChangedOnBothSides {
                        files: files.clone(),
                        ahead: ahead.clone(),
                    },
                });
            }
            Replay::Unreplayable { number, cause } => {
                return Break(Step::RemoveLabel {
                    number: *number,
                    reason: Removal::Unreplayable {
                        cause: cause.clone(),
                    },
                });
            }
            Replay::Unavailable => return Break(Step::Wait),
        };
        if verdict(statuses, &settings.checks) != Verdict::Failed {
            return Continue(Batch {
                record: record(inputs, tip, lasts),
            });
        }
        if count == 1 {
            return Break(Step::RemoveLabel {
                number: prs[0].number,
                reason: Removal::CandidateFailed {
                    candidate: tip.clone(),
                },
            });
        }
        count = count.div_ceil(2);
    }
}

fn record(inputs: CandidateInputs, tip: &CommitId, lasts: &[CommitId]) -> TipRecord {
    TipRecord {
        tip: tip.clone(),
        base: inputs.base,
        method: inputs.method,
        prs: (inputs.prs.into_iter().zip(lasts))
            .map(|(pr, last)| RecordedPr {
                number: pr.number,
                head: pr.head,
                last: last.clone(),
                message: pr.message,
            })
            .collect(),
    }
}

/// Finishes exactly the PRs the landed tip replayed, skipping what is done,
/// and deletes the queue branch last.
fn finish_landing(tip: &VerifiedTip<'_>, snapshot: &Snapshot) -> ControlFlow<Step, Infallible> {
    for recorded in &tip.record().prs {
        let Some(pr) = snapshot.pr(recorded.number) else {
            continue;
        };
        let landed_head = pr.head == recorded.head;
        if pr.state == PrState::Open && landed_head {
            return Break(Step::MarkMerged {
                number: pr.number,
                commit: recorded.last.clone(),
            });
        }
        if pr.label.is_some() {
            return Break(match landed_head {
                true => Step::Unlabel { number: pr.number },
                false => Step::RemoveLabel {
                    number: pr.number,
                    reason: Removal::EarlierHeadLanded {
                        commit: recorded.last.clone(),
                    },
                },
            });
        }
    }
    Break(Step::DeleteQueueBranch)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Verdict {
    Pending,
    Passed,
    Failed,
}

/// A candidate without gating checks never passes.
fn verdict(statuses: &BTreeMap<String, StatusState>, checks: &[String]) -> Verdict {
    let states: Vec<_> = (checks.iter())
        .map(|check| statuses.get(check).copied())
        .collect();
    if states.contains(&Some(StatusState::Failure)) {
        Verdict::Failed
    } else if !states.is_empty()
        && states
            .iter()
            .all(|state| *state == Some(StatusState::Success))
    {
        Verdict::Passed
    } else {
        Verdict::Pending
    }
}

#[cfg(test)]
mod tests;
