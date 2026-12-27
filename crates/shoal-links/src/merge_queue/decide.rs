use std::collections::BTreeMap;
use std::convert::Infallible;
use std::ops::ControlFlow::{self, Break, Continue};

use shoal_forge_types::numbers::RunNumber;
use shoal_refs::CommitId;

use crate::merge_queue::snapshot::{
    CandidateCheck, CandidateInputs, OwnChecks, PrHead, PrState, QueuePr, RecordedPr, Replay,
    Settings, Snapshot, TipRecord,
};
use crate::merge_queue::step::{Batch, Removal, Step};
use crate::merge_queue::verify::{VerifiedTip, verify};

pub fn decide(snapshot: &Snapshot, settings: &Settings) -> Step {
    match next(snapshot, settings) {
        Break(Step::Wait) => cancel_replaced_runs(snapshot),
        Break(step) => step,
        Continue(never) => match never {},
    }
}

/// A landed candidate's runs go on: the default branch's commit shows their
/// results.
fn cancel_replaced_runs(snapshot: &Snapshot) -> Step {
    let replaced: Vec<RunNumber> = (snapshot.unfinished_runs.iter())
        .filter(|run| !run.landed && snapshot.queue_branch.as_ref() != Some(&run.commit))
        .map(|run| run.number)
        .collect();
    match replaced.is_empty() {
        true => Step::Wait,
        false => Step::CancelRuns(replaced),
    }
}

fn next(snapshot: &Snapshot, settings: &Settings) -> ControlFlow<Step, Infallible> {
    let verified = verify(snapshot)?;
    if snapshot.record_landed {
        match &verified {
            Some(verified) => return finish_landing(verified, snapshot),
            None if unread_replay_unavailable(snapshot) => return Break(Step::Wait),
            None => {}
        }
    }
    remove_first_unqueued(snapshot)?;
    if let Some(verified) = &verified {
        match standing(verified, snapshot) {
            Standing::Current => return continue_batch(verified, snapshot, settings),
            Standing::Unread => return Break(Step::Wait),
            Standing::Stale => {}
        }
    }
    let batch = new_batch(snapshot, settings)?;
    let empty = snapshot.queue_branch.is_none() && snapshot.record.is_none();
    // A push that leaves the branch where it is starts no run, so the branch
    // goes first where only its record was lost.
    let held = |batch: &Batch| snapshot.queue_branch.as_ref() == Some(&batch.record.tip);
    Break(match (batch, empty) {
        (Some(batch), true) => Step::Start(batch),
        (Some(batch), false) if held(&batch) => Step::DeleteQueueBranch,
        (Some(batch), false) => Step::Replace(batch),
        (None, true) => Step::Wait,
        (None, false) => Step::DeleteQueueBranch,
    })
}

/// The PRs whose label counts, in the order their labels were added. A PR
/// the round could not read is none of them, so it neither joins a batch nor
/// loses its label: a failed read is no sign that it changed.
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

/// How a batch stands against what the snapshot read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Standing {
    /// The queue branch holds the batch and nothing it replays changed. A PR
    /// that is admitted later does not make it stale.
    Current,
    /// The batch would be current, but it holds a queued PR the round could
    /// not read, which may have changed.
    Unread,
    Stale,
}

fn standing(tip: &VerifiedTip<'_>, snapshot: &Snapshot) -> Standing {
    let record = tip.record();
    let held = snapshot.queue_branch.as_ref() == Some(tip.commit())
        && record.base == snapshot.default_head;
    let prs: Vec<Standing> = (record.prs.iter())
        .map(|recorded| recorded_standing(recorded, snapshot))
        .collect();
    if !held || prs.contains(&Standing::Stale) {
        Standing::Stale
    } else if prs.contains(&Standing::Unread) {
        Standing::Unread
    } else {
        Standing::Current
    }
}

/// An unread PR that the list of queued PRs leaves out lost its label or is
/// gone, either of which makes its batch stale.
fn recorded_standing(recorded: &RecordedPr, snapshot: &Snapshot) -> Standing {
    if let Some(unread) = snapshot.unread(recorded.number) {
        return match unread.queued {
            true => Standing::Unread,
            false => Standing::Stale,
        };
    }
    let still_queued = snapshot.pr(recorded.number).is_some_and(|pr| {
        pr.state == PrState::Open
            && pr.label.is_some()
            && pr.head == recorded.head
            && removal(pr, snapshot).is_none()
    });
    match still_queued {
        true => Standing::Current,
        false => Standing::Stale,
    }
}

fn continue_batch(
    tip: &VerifiedTip<'_>,
    snapshot: &Snapshot,
    settings: &Settings,
) -> ControlFlow<Step, Infallible> {
    let record = tip.record();
    let before_push = |run: RunNumber| record.after.is_some_and(|after| run <= after);
    let counts = |run: Option<RunNumber>| !run.is_some_and(before_push);
    match verdict(tip.checks(), &settings.checks, counts) {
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
        let (tip, lasts, checks) = match replay {
            Replay::Built { tip, lasts, checks } => (tip, lasts, checks),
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
        // The push tests the candidate anew, whatever was cancelled before.
        if verdict(checks, &settings.checks, |_| false) != Verdict::Failed {
            return Continue(Batch {
                record: record(inputs, tip, lasts, snapshot.newest_run),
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

fn record(
    inputs: CandidateInputs,
    tip: &CommitId,
    lasts: &[CommitId],
    after: Option<RunNumber>,
) -> TipRecord {
    TipRecord {
        tip: tip.clone(),
        base: inputs.base,
        method: inputs.method,
        after,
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

/// Whether the record names a PR the round could not read, and its replay
/// lacks a commit: perhaps only that PR's head, which did not fetch. A replay
/// that contradicts the record proves it wrong, whatever is unread.
fn unread_replay_unavailable(snapshot: &Snapshot) -> bool {
    let Some(record) = &snapshot.record else {
        return false;
    };
    let unread = (record.prs.iter()).any(|recorded| snapshot.unread(recorded.number).is_some());
    unread && snapshot.replay(&record.inputs()) == Some(&Replay::Unavailable)
}

/// Finishes exactly the PRs the landed tip replayed, skipping what is done,
/// and deletes the queue branch last. The record is all that names a landed
/// PR the round could not read, so it stays until the PR reads.
fn finish_landing(tip: &VerifiedTip<'_>, snapshot: &Snapshot) -> ControlFlow<Step, Infallible> {
    let mut unread = false;
    for recorded in &tip.record().prs {
        if snapshot.unread(recorded.number).is_some() {
            unread = true;
            continue;
        }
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
    Break(match unread {
        true => Step::Wait,
        false => Step::DeleteQueueBranch,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Verdict {
    Pending,
    Passed,
    Failed,
}

/// A candidate without gating checks never passes. A cancelled check fails
/// it where the cancellation of its run `counts`, and is pending otherwise.
fn verdict(
    results: &BTreeMap<String, CandidateCheck>,
    checks: &[String],
    counts: impl Fn(Option<RunNumber>) -> bool,
) -> Verdict {
    let verdicts: Vec<Verdict> = (checks.iter())
        .map(|check| match results.get(check) {
            Some(CandidateCheck::Passed) => Verdict::Passed,
            Some(CandidateCheck::Failed) => Verdict::Failed,
            Some(CandidateCheck::Cancelled { run }) if counts(*run) => Verdict::Failed,
            Some(CandidateCheck::Pending | CandidateCheck::Cancelled { .. }) | None => {
                Verdict::Pending
            }
        })
        .collect();
    if verdicts.contains(&Verdict::Failed) {
        Verdict::Failed
    } else if verdicts.is_empty() || verdicts.contains(&Verdict::Pending) {
        Verdict::Pending
    } else {
        Verdict::Passed
    }
}

#[cfg(test)]
mod tests;
