use shoal_forge_types::numbers::RunNumber;
use shoal_git::candidate::Unreplayable;
use shoal_refs::CommitId;

use crate::merge_queue::snapshot::{CandidateInputs, TipRecord};

/// Each push expects the queue's record as the snapshot read it, and changes
/// it, so a step decided on an older snapshot fails rather than undo a later
/// one. Git checks no expected value of a ref that a push leaves unchanged,
/// so the record is the queue's only lock.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// Replay these inputs, read the statuses on the result, and decide again.
    Build(CandidateInputs),
    /// Remove the PR's label and comment on the PR with the reason.
    RemoveLabel {
        number: u64,
        reason: Removal,
    },
    /// Remove the label of a PR that merged, without a comment.
    Unlabel {
        number: u64,
    },
    /// Push the queue branch and write its record where none was.
    Start(Batch),
    /// Push the queue branch and replace its record.
    Replace(Batch),
    /// Fast-forward the default branch to `tip`, expecting it at `base`, and
    /// rewrite the record as landing in the same atomic push.
    Land {
        base: CommitId,
        tip: CommitId,
    },
    MarkMerged {
        number: u64,
        commit: CommitId,
    },
    /// Delete the queue branch, expecting the commit the snapshot read, and
    /// its record.
    DeleteQueueBranch,
    /// Cancel these unfinished runs of candidates that left the queue branch
    /// without landing. The queue has nothing else to do.
    CancelRuns(Vec<RunNumber>),
    /// Nothing changes until the forge does.
    Wait,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Batch {
    pub record: TipRecord,
}

/// Why a PR leaves the queue, for the comment on it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Removal {
    /// The PR closed without merging.
    Closed,
    HeadMoved,
    OwnChecksFailed,
    Draft,
    OtherBase,
    Conflicts,
    /// The PR and the PRs queued before it on the default branch changed
    /// these sensitive files since they forked.
    ChangedOnBothSides {
        files: Vec<String>,
        /// The PRs ahead in the batch that changed one of the files, which
        /// the default branch lacks until they land.
        ahead: Vec<u64>,
    },
    /// The method cannot replay the PR.
    Unreplayable {
        cause: Unreplayable,
    },
    /// A candidate of this PR alone failed a gating check.
    CandidateFailed {
        candidate: CommitId,
    },
    /// The PR's head moved after the head the label covered landed.
    EarlierHeadLanded {
        commit: CommitId,
    },
}
