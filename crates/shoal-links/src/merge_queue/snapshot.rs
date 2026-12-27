use std::collections::BTreeMap;

use shoal_forge_types::items::action::MergeMethod;
use shoal_forge_types::numbers::RunNumber;
use shoal_git::candidate::Unreplayable;
use shoal_protocol::time::UnixTime;
use shoal_refs::{BranchName, CommitId};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    pub batch_size: usize,
    pub method: MergeMethod,
    /// The commit status contexts a candidate must pass.
    pub checks: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    pub default_branch: BranchName,
    pub default_head: CommitId,
    /// Every PR that carries the queue's label, whatever its state, and
    /// every PR the queue tip's record names, that the round read.
    pub prs: Vec<QueuePr>,
    /// The PRs of the same kinds that the round could not read.
    pub unread: Vec<UnreadPr>,
    pub queue_branch: Option<CommitId>,
    /// What the last push to the queue claims it replays. Anyone who can push
    /// may write it, so the decision trusts it only once a rebuilt candidate
    /// matches it.
    pub record: Option<TipRecord>,
    /// Whether the default branch contains the record's tip.
    pub record_landed: bool,
    /// The unfinished CI runs on the queue branch, whatever commit it held
    /// when they started.
    pub unfinished_runs: Vec<QueueRun>,
    /// The newest CI run on the queue branch, unless the forge names none.
    pub newest_run: Option<RunNumber>,
    pub candidates: Vec<Candidate>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueueRun {
    pub number: RunNumber,
    pub commit: CommitId,
    /// Whether the default branch contains the run's commit.
    pub landed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueuePr {
    pub number: u64,
    pub state: PrState,
    pub head: CommitId,
    pub base: BranchName,
    pub draft: bool,
    /// Only a label the user's login added counts.
    pub label: Option<QueueLabel>,
    pub checks: OwnChecks,
    /// The message a squash gives the PR's commit, from its title and
    /// description as they read now.
    pub message: String,
    /// Whether the gates `shoal merge` applies, such as a required review,
    /// hold at the PR's head.
    pub gates_hold: bool,
}

/// A PR whose read failed, which tells nothing of it: not even that it is
/// gone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnreadPr {
    pub number: u64,
    /// Whether the list of queued PRs names it.
    pub queued: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrState {
    Open,
    Merged,
    Closed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueueLabel {
    pub added_at: UnixTime,
    /// The PR's head when the label was added, unless the forge's history
    /// does not say, which counts as a head that moved since.
    pub head: Option<CommitId>,
}

/// The checks on the PR's own head, as one result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OwnChecks {
    Pending,
    Passed,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TipRecord {
    pub tip: CommitId,
    pub base: CommitId,
    pub method: MergeMethod,
    /// The queue branch's newest run before the push that wrote the record.
    /// The candidate may have been tested before, and a run up to this one
    /// that was cancelled says nothing about it.
    pub after: Option<RunNumber>,
    pub prs: Vec<RecordedPr>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordedPr {
    pub number: u64,
    pub head: CommitId,
    /// The candidate's commit that replays the PR's last commit.
    pub last: CommitId,
    /// The squash message the candidate replayed the PR with, so that an
    /// edit of the PR's text after the batch changes none of its commits.
    pub message: String,
}

/// Replaying the same inputs gives the same commits on every machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CandidateInputs {
    pub base: CommitId,
    pub method: MergeMethod,
    pub prs: Vec<PrHead>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrHead {
    pub number: u64,
    pub head: CommitId,
    /// The message a squash gives the PR's commit.
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub inputs: CandidateInputs,
    pub replay: Replay,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Replay {
    Built {
        tip: CommitId,
        /// The replayed last commit of each PR, in the inputs' order.
        lasts: Vec<CommitId>,
        /// The latest result of each check on `tip`.
        checks: BTreeMap<String, CandidateCheck>,
    },
    Conflicts {
        number: u64,
    },
    /// The PR and the candidate before it both changed these sensitive
    /// files since they forked, such as two picks of one version number,
    /// which Git merges cleanly.
    ChangedOnBothSides {
        number: u64,
        files: Vec<String>,
        /// The PRs ahead in the batch that changed one of the files.
        ahead: Vec<u64>,
    },
    /// The method cannot replay the PR.
    Unreplayable {
        number: u64,
        cause: Unreplayable,
    },
    /// The base or a PR head is no commit the caller can fetch.
    Unavailable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CandidateCheck {
    Pending,
    Passed,
    Failed,
    /// Cancelled with its CI run, where the check links one.
    Cancelled {
        run: Option<RunNumber>,
    },
}

impl TipRecord {
    pub fn inputs(&self) -> CandidateInputs {
        CandidateInputs {
            base: self.base.clone(),
            method: self.method,
            prs: (self.prs.iter())
                .map(|pr| PrHead {
                    number: pr.number,
                    head: pr.head.clone(),
                    message: pr.message.clone(),
                })
                .collect(),
        }
    }
}

impl Snapshot {
    pub fn replay(&self, inputs: &CandidateInputs) -> Option<&Replay> {
        (self.candidates.iter())
            .find(|candidate| candidate.inputs == *inputs)
            .map(|candidate| &candidate.replay)
    }

    pub fn pr(&self, number: u64) -> Option<&QueuePr> {
        self.prs.iter().find(|pr| pr.number == number)
    }

    pub fn unread(&self, number: u64) -> Option<&UnreadPr> {
        self.unread.iter().find(|pr| pr.number == number)
    }
}
