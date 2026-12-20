//! What a local merge's worker and the daemon exchange: the worker reports
//! what a step did, and the daemon, which records where the merge stands
//! and ends its operation, answers with the step to take next.
//! `docs/design/git.md` (Recorded merges) describes the steps.
use std::path::PathBuf;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_refs::CommitId;

use super::Failure;
use crate::model::{MergePush, MergedBranch};

shoal_states::states! {
    /// A step a merge's worker takes.
    MergeStep {
        Merge => "merge",
        Push => "push",
    }
}

/// What a merge's worker reports: that it began, or how a step went.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum MergeEvent {
    /// The worker began, and asks for its first step.
    Begun,
    Merged {
        merged: Box<MergedBranch>,
    },
    Pushed,
    Failed {
        step: MergeStep,
        failure: Failure,
    },
}

/// The step the daemon has a merge's worker take next.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum MergeAction {
    /// Merge the workspace's branch into the default branch, as the
    /// operation's options say, in a merge execution.
    Merge,
    /// Push `commit`, which the merge left on the default branch, from the
    /// repository of the worktree at `path` to the branch `push` names.
    Push {
        path: PathBuf,
        push: MergePush,
        commit: CommitId,
    },
    /// The merge ended, and the worker exits.
    End,
}

impl MergeAction {
    /// The step the action takes, which its result reports; none once the
    /// merge ended.
    pub fn step(&self) -> Option<MergeStep> {
        Some(match self {
            Self::Merge => MergeStep::Merge,
            Self::Push { .. } => MergeStep::Push,
            Self::End => return None,
        })
    }
}
