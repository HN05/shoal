//! What the daemon does around the decision: read the forge into a snapshot
//! and build each candidate the decision asks for.
use std::collections::BTreeMap;

use anyhow::{Context, Result, bail};
use shoal_forge_types::items::action::MergeMethod;
use shoal_forge_types::numbers::RunNumber;
use shoal_protocol::time::UnixTime;
use shoal_refs::{BranchName, CommitId};

use super::spec::{self, Branch, Checks, Commit, Label, PrHead, PrState, Record};
use crate::merge_queue::snapshot::{
    self as queue, Candidate, CandidateCheck, CandidateInputs, OwnChecks, QueueLabel, QueuePr,
    QueueRun, RecordedPr, Replay, Settings, Snapshot, TipRecord, UnreadPr,
};
use crate::merge_queue::step::{Removal, Step};

const CHECK: &str = "ci / test (push)";
const BUILDS: usize = 16;

fn settings() -> Settings {
    Settings {
        batch_size: 3,
        method: MergeMethod::Squash,
        checks: vec![CHECK.to_owned()],
    }
}

pub(super) fn decided(forge: &spec::Forge) -> Result<Step> {
    let mut snapshot = snapshot(forge);
    for _ in 0..BUILDS {
        match crate::merge_queue::decide(&snapshot, &settings()) {
            Step::Build(inputs) => {
                let replay = build(forge, &inputs)?;
                snapshot.candidates.push(Candidate { inputs, replay });
            }
            step => return Ok(step),
        }
    }
    bail!("the decision asked for more than {BUILDS} candidates")
}

pub(super) fn pushes_failed(forge: &spec::Forge, step: &Step) -> Result<bool> {
    let pushed = match step {
        Step::Start(batch) | Step::Replace(batch) => &batch.record.tip,
        _ => return Ok(false),
    };
    Ok(forge.failed.contains(&commit(pushed)?))
}

/// Whether `step` changes a PR the decision could not read, or a batch that
/// holds one, as the spec's `touchesUnread` says.
pub(super) fn touches_unread(forge: &spec::Forge, step: &Step) -> Result<bool> {
    let unread = |number: u64| Ok(forge.unread.contains(&i64::try_from(number)?));
    let holds_unread = |tip: &CommitId| -> Result<bool> {
        Ok(commit(tip)?
            .prs
            .iter()
            .any(|pr| forge.unread.contains(&pr.pr)))
    };
    match step {
        Step::Wait | Step::Build(_) | Step::CancelRuns(_) => Ok(false),
        Step::RemoveLabel { number, .. } | Step::Unlabel { number } => unread(*number),
        Step::MarkMerged { number, .. } => unread(*number),
        Step::Start(batch) | Step::Replace(batch) => holds_unread(&batch.record.tip),
        Step::Land { tip, .. } => holds_unread(tip),
        Step::DeleteQueueBranch => match &forge.queue.record {
            Record::Recorded(record) if holds(&forge.history, &record.tip) => {
                Ok(record.prs.iter().any(|pr| forge.unread.contains(&pr.pr)))
            }
            _ => Ok(false),
        },
    }
}

/// Whether `step` removes a PR for a candidate that neither failed nor had
/// the newest of its runs cancelled.
pub(super) fn blames_wrongly(forge: &spec::Forge, step: &Step) -> Result<bool> {
    let Step::RemoveLabel {
        reason: Removal::CandidateFailed { candidate },
        ..
    } = step
    else {
        return Ok(false);
    };
    let tip = commit(candidate)?;
    let newest_cancelled = forge.cancelled.iter().any(|run| {
        let mut later = forge.runs.iter().filter(|later| later.id > run.id);
        run.tip == tip && !later.any(|later| later.tip == tip)
    });
    Ok(!forge.failed.contains(&tip) && !newest_cancelled)
}

/// The model numbers runs from 1, and 0 stands for none.
fn run_number(id: i64) -> Option<RunNumber> {
    (u64::try_from(id).ok())
        .filter(|id| *id > 0)
        .map(RunNumber::new)
}

pub(super) fn run_id(number: RunNumber) -> Result<i64> {
    Ok(number.get().try_into()?)
}

pub(super) fn commit_id(commit: &Commit) -> CommitId {
    let prs: String = (commit.prs.iter())
        .map(|pr| format!("+{}@{}", pr.pr, pr.head))
        .collect();
    CommitId::from(format!("v{}{prs}", commit.base))
}

pub(super) fn commit(id: &CommitId) -> Result<Commit> {
    let text = id
        .as_str()
        .strip_prefix('v')
        .context("no commit of the model")?;
    let mut parts = text.split('+');
    let base = parts.next().unwrap_or_default().parse()?;
    let prs = parts
        .map(|part| {
            let (pr, head) = part.split_once('@').context("no replayed PR")?;
            Ok(PrHead {
                pr: pr.parse()?,
                head: head.parse()?,
            })
        })
        .collect::<Result<_>>()?;
    Ok(Commit { base, prs })
}

fn pr_head(pr: i64, head: i64) -> CommitId {
    CommitId::from(format!("pr{pr}h{head}"))
}

fn head_of(id: &CommitId) -> Result<i64> {
    let (_, head) = id.as_str().split_once('h').context("no PR head")?;
    Ok(head.parse()?)
}

fn number(pr: i64) -> u64 {
    u64::try_from(pr).expect("PR numbers are positive")
}

fn version(forge: &spec::Forge, id: &CommitId) -> Option<i64> {
    let index = forge
        .history
        .iter()
        .position(|held| commit_id(held) == *id)?;
    i64::try_from(index).ok()
}

pub(super) fn holds(history: &[Commit], commit: &Commit) -> bool {
    history.iter().any(|held| {
        held.base == commit.base
            && held.prs.len() >= commit.prs.len()
            && held.prs.starts_with(&commit.prs)
    })
}

fn prefix(base: i64, prs: &[PrHead], count: usize) -> Commit {
    Commit {
        base,
        prs: prs[..count].to_vec(),
    }
}

/// The list of queued PRs names an unread PR that is open and labelled.
fn snapshot(forge: &spec::Forge) -> Snapshot {
    let main = BranchName::from("main");
    let (read, unread): (Vec<_>, Vec<_>) =
        (forge.pr_states.iter()).partition(|(pr, _)| !forge.unread.contains(pr));
    let unread = (unread.into_iter())
        .map(|(&pr, state)| UnreadPr {
            number: number(pr),
            queued: *state == PrState::Open && forge.labels[&pr] != Label::Unlabelled,
        })
        .collect();
    let prs = (read.into_iter())
        .map(|(&pr, state)| QueuePr {
            number: number(pr),
            state: match state {
                PrState::Open => queue::PrState::Open,
                PrState::Merged(_) => queue::PrState::Merged,
            },
            head: pr_head(pr, forge.heads[&pr]),
            base: main.clone(),
            draft: false,
            label: match forge.labels[&pr] {
                Label::Unlabelled => None,
                Label::Labelled(label) => Some(QueueLabel {
                    added_at: UnixTime::from_seconds(label.at),
                    head: Some(pr_head(pr, label.head)),
                }),
            },
            checks: match forge.checks[&pr] {
                Checks::Pending => OwnChecks::Pending,
                Checks::Passed => OwnChecks::Passed,
                Checks::Failed => OwnChecks::Failed,
            },
            message: message(pr),
            gates_hold: true,
        })
        .collect();
    let record = match &forge.queue.record {
        Record::NoRecord => None,
        Record::Recorded(record) => Some(record),
    };
    Snapshot {
        default_branch: main,
        default_head: commit_id(forge.history.last().expect("a default branch")),
        prs,
        unread,
        queue_branch: match &forge.queue.branch {
            Branch::NoBranch => None,
            Branch::At(commit) => Some(commit_id(commit)),
        },
        record: record.map(|record| tip_record(forge, record)),
        record_landed: record.is_some_and(|record| holds(&forge.history, &record.tip)),
        unfinished_runs: (forge.runs.iter())
            .map(|run| QueueRun {
                number: run_number(run.id).expect("runs count from 1"),
                commit: commit_id(&run.tip),
                landed: holds(&forge.history, &run.tip),
            })
            .collect(),
        newest_run: run_number(forge.newest_run),
        candidates: Vec::new(),
    }
}

fn tip_record(forge: &spec::Forge, record: &spec::RecordOf) -> TipRecord {
    let base = usize::try_from(record.base).expect("a record on a version of the default branch");
    TipRecord {
        tip: commit_id(&record.tip),
        base: commit_id(&forge.history[base]),
        method: MergeMethod::Squash,
        after: run_number(record.after),
        prs: (record.prs.iter().enumerate())
            .map(|(index, pr)| RecordedPr {
                number: number(pr.pr),
                head: pr_head(pr.pr, pr.head),
                last: commit_id(&prefix(record.base, &record.prs, index + 1)),
                message: message(pr.pr),
            })
            .collect(),
    }
}

/// The model's PRs never change their text.
fn message(pr: i64) -> String {
    format!("PR {pr}")
}

fn build(forge: &spec::Forge, inputs: &CandidateInputs) -> Result<Replay> {
    let Some(base) = version(forge, &inputs.base) else {
        return Ok(Replay::Unavailable);
    };
    let prs: Vec<PrHead> = (inputs.prs.iter())
        .map(|pr| {
            Ok(PrHead {
                pr: i64::try_from(pr.number)?,
                head: head_of(&pr.head)?,
            })
        })
        .collect::<Result<_>>()?;
    let built = prefix(base, &prs, prs.len());
    let cancelled = forge.cancelled.iter().find(|run| run.tip == built);
    let check = if forge.passed.contains(&built) {
        Some(CandidateCheck::Passed)
    } else if forge.failed.contains(&built) {
        Some(CandidateCheck::Failed)
    } else {
        cancelled.map(|run| CandidateCheck::Cancelled {
            run: run_number(run.id),
        })
    };
    Ok(Replay::Built {
        tip: commit_id(&built),
        lasts: (1..=prs.len())
            .map(|count| commit_id(&prefix(base, &prs, count)))
            .collect(),
        checks: check
            .map(|check| (CHECK.to_owned(), check))
            .into_iter()
            .collect::<BTreeMap<_, _>>(),
    })
}

pub(super) fn record(forge: &spec::Forge, record: &TipRecord) -> Result<spec::RecordOf> {
    let base = version(forge, &record.base).context("a record on no commit of the model")?;
    let prs = (record.prs.iter())
        .map(|pr| {
            Ok(PrHead {
                pr: i64::try_from(pr.number)?,
                head: head_of(&pr.head)?,
            })
        })
        .collect::<Result<_>>()?;
    Ok(spec::RecordOf {
        tip: commit(&record.tip)?,
        base,
        prs,
        landing: false,
        after: record.after.map_or(Ok(0), run_id)?,
    })
}

pub(super) fn spec_step(step: &Step) -> Result<spec::Step> {
    let pr = |number: u64| i64::try_from(number);
    Ok(match step {
        Step::Wait => spec::Step::Wait,
        Step::RemoveLabel { number, reason } => spec::Step::RemoveLabel(spec::Removal {
            pr: pr(*number)?,
            reason: reason_of(reason)?,
        }),
        Step::Unlabel { number } => spec::Step::Unlabel(pr(*number)?),
        Step::Start(batch) => spec::Step::Start(commit(&batch.record.tip)?),
        Step::Replace(batch) => spec::Step::Replace(commit(&batch.record.tip)?),
        Step::Land { base, tip } => spec::Step::Land(spec::Landing {
            base: commit(base)?,
            tip: commit(tip)?,
        }),
        Step::MarkMerged {
            number,
            commit: merged,
        } => spec::Step::MarkMerged(spec::Merge {
            pr: pr(*number)?,
            commit: commit(merged)?,
        }),
        Step::DeleteQueueBranch => spec::Step::DeleteQueueBranch,
        Step::CancelRuns(runs) => {
            spec::Step::CancelRuns(runs.iter().copied().map(run_id).collect::<Result<_>>()?)
        }
        Step::Build(_) => bail!("a build is no step the forge sees"),
    })
}

fn reason_of(reason: &Removal) -> Result<spec::Reason> {
    Ok(match reason {
        Removal::HeadMoved => spec::Reason::HeadMoved,
        Removal::OwnChecksFailed => spec::Reason::OwnChecksFailed,
        Removal::CandidateFailed { candidate } => spec::Reason::CandidateFailed(commit(candidate)?),
        Removal::EarlierHeadLanded { commit: landed } => {
            spec::Reason::EarlierHeadLanded(commit(landed)?)
        }
        Removal::Closed
        | Removal::Draft
        | Removal::OtherBase
        | Removal::Conflicts
        | Removal::ChangedOnBothSides { .. }
        | Removal::Unreplayable { .. } => {
            bail!("the spec models no {reason:?}")
        }
    })
}
