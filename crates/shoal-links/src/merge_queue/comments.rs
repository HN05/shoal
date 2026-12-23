//! What the queue says on a PR it takes out.
use shoal_git::candidate::Unreplayable;
use shoal_refs::{BranchName, CommitId};

use crate::merge_queue::step::Removal;

/// The failed gating check of a candidate, for the comment on the PR at
/// fault.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FailedCheck {
    pub name: String,
    /// The check's link, such as its run's page.
    pub target: String,
}

pub struct Queue<'a> {
    pub label: &'a str,
    pub default_branch: &'a BranchName,
}

/// The comment on a PR that leaves the queue for `reason`. `failed` names a
/// failed candidate's check when the forge reported one.
pub fn removal_comment(
    queue: &Queue<'_>,
    reason: &Removal,
    failed: Option<&FailedCheck>,
) -> String {
    let (label, default) = (queue.label, queue.default_branch);
    let again = format!("Add the `{label}` label again to queue it once that is fixed.");
    let why = match reason {
        Removal::Closed => "this PR closed without merging".to_owned(),
        Removal::HeadMoved => {
            format!(
                "its head moved after the `{label}` label was added, which covers only the head it was added at"
            )
        }
        Removal::OwnChecksFailed => "a check on its head failed".to_owned(),
        Removal::Draft => "it is a draft".to_owned(),
        Removal::OtherBase => format!("its base is not `{default}`"),
        Removal::Conflicts => {
            format!("it conflicts with `{default}` together with the PRs queued before it")
        }
        Removal::Unreplayable {
            cause: Unreplayable::Parentless(commit),
        } => format!("a rebase cannot replay its commit {commit}, which has no parent"),
        Removal::Unreplayable {
            cause: Unreplayable::Unrelated,
        } => format!("it shares no history with `{default}`, so a squash cannot replay it"),
        Removal::CandidateFailed { candidate } => candidate_failed(default, candidate, failed),
        Removal::EarlierHeadLanded { commit } => {
            return format!(
                "The merge queue landed this PR's earlier head on `{default}` as {commit}, and its \
                 head moved since, so the queue removed the `{label}` label. Open a new PR for the \
                 commits after it."
            );
        }
    };
    let again = match reason {
        Removal::Closed => String::new(),
        _ => format!(" {again}"),
    };
    format!("The merge queue removed the `{label}` label: {why}.{again}")
}

fn candidate_failed(
    default: &BranchName,
    candidate: &CommitId,
    failed: Option<&FailedCheck>,
) -> String {
    let check = match failed {
        Some(failed) => format!("the check {} ({})", failed.name, failed.target),
        None => "a gating check".to_owned(),
    };
    format!("this PR on `{default}` alone, as candidate {candidate}, failed {check}")
}

#[cfg(test)]
mod tests;
