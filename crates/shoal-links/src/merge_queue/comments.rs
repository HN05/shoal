//! What the queue says on a PR it takes out.
use shoal_forge_types::{
    ci::job_failure::{JobEnding, JobFailure, TEST_NAME_BYTES},
    items::action::same_user,
};
use shoal_git::candidate::Unreplayable;
use shoal_refs::{BranchName, CommitId};

use crate::merge_queue::step::Removal;

/// Ends every comment the queue writes, so that the machine of the PR's
/// space can tell it, together with its author, from anyone else's.
pub const MARKER: &str = "<!-- shoal:merge-queue -->";

/// The failed tests a comment names; it counts the others.
const NAMED_TESTS: usize = 5;

/// The gating check a candidate did not pass, for the comment on the PR
/// that leaves the queue for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FailedCheck {
    pub name: String,
    /// The check's link, such as its run's page.
    pub target: String,
    /// Whether the check was cancelled, which says nothing against the PR.
    pub cancelled: bool,
    /// How its job failed, where its log could be read.
    pub failure: Option<JobFailure>,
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
        Removal::ChangedOnBothSides { files, ahead } => {
            changed_on_both_sides(default, files, ahead)
        }
        Removal::Unreplayable {
            cause: Unreplayable::Parentless(commit),
        } => format!("a rebase cannot replay its commit {commit}, which has no parent"),
        Removal::Unreplayable {
            cause: Unreplayable::Unrelated,
        } => format!("it shares no history with `{default}`, so a squash cannot replay it"),
        Removal::CandidateFailed { candidate } => candidate_failed(default, candidate, failed),
        Removal::EarlierHeadLanded { commit } => {
            return marked(format!(
                "The merge queue landed this PR's earlier head on `{default}` as {commit}, and its \
                 head moved since, so the queue removed the `{label}` label. Open a new PR for the \
                 commits after it."
            ));
        }
    };
    let cancelled = failed.is_some_and(|failed| failed.cancelled);
    let again = match reason {
        Removal::Closed => String::new(),
        Removal::CandidateFailed { .. } if cancelled => {
            format!(
                " Rerun the candidate's cancelled checks, then add the `{label}` label again to \
                 queue it."
            )
        }
        _ => format!(" {again}"),
    };
    marked(format!(
        "The merge queue removed the `{label}` label: {why}.{again}"
    ))
}

fn marked(text: String) -> String {
    format!("{text}\n\n{MARKER}")
}

/// Whether `body` ends as the queue's comments do, whoever wrote it.
pub fn carries_marker(body: &str) -> bool {
    body.trim_end().ends_with(MARKER)
}

/// What the PR's space hears of `body`, a comment by `author`: its text,
/// where `queue`, the login the queue acts with, wrote it with the marker.
/// Anyone may write the marker, and the text reaches an agent.
pub fn notice(author: &str, body: &str, queue: &str) -> Option<String> {
    let text = body.trim_end().strip_suffix(MARKER)?;
    same_user(author, queue).then(|| text.trim_end().to_owned())
}

fn candidate_failed(
    default: &BranchName,
    candidate: &CommitId,
    failed: Option<&FailedCheck>,
) -> String {
    let tested = format!("this PR on `{default}` alone, as candidate {candidate},");
    let Some(failed) = failed else {
        return format!("{tested} failed a gating check");
    };
    let check = format!("the check {} ({})", code(&failed.name), failed.target);
    let how = (failed.failure.as_ref()).map_or_else(String::new, failure_clauses);
    match failed.cancelled {
        true => format!("{tested} was not fully tested: {check} was cancelled{how}"),
        false => format!("{tested} failed {check}{how}"),
    }
}

fn changed_on_both_sides(default: &BranchName, files: &[String], ahead: &[u64]) -> String {
    let files = (files.iter().map(|file| code(file)))
        .collect::<Vec<_>>()
        .join(", ");
    let holds = "and the repository lists those files as holding a number each change picks";
    if ahead.is_empty() {
        return format!(
            "this PR and `{default}` both changed {files} since they forked, {holds}; update \
             this PR from `{default}` and pick a number past theirs"
        );
    }
    let ahead = (ahead.iter().map(|number| format!("#{number}")))
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        "this PR changed {files}, which {ahead}, queued before it, changed too, {holds}; once \
         they land, update this PR from `{default}` and pick a number past theirs"
    )
}

/// The failed step, why the job ended where its log does not say, and the
/// failed tests, each after a semicolon.
fn failure_clauses(failure: &JobFailure) -> String {
    let mut clauses = Vec::new();
    if let Some(step) = &failure.step {
        clauses.push(format!("failed step: {}", code(step)));
    }
    clauses.extend((failure.ending.and_then(JobEnding::explanation)).map(str::to_owned));
    let tests = &failure.failed_tests;
    let mut named: Vec<String> = (tests.names.iter().take(NAMED_TESTS))
        .map(|name| code(name))
        .collect();
    let rest = tests.names.len() - named.len() + tests.unlisted;
    if rest > 0 {
        named.push(format!("{rest} more"));
    }
    if !named.is_empty() {
        clauses.push(format!("failed tests: {}", named.join(", ")));
    }
    (clauses.iter())
        .map(|clause| format!("; {clause}"))
        .collect()
}

/// `text` from a log as a code span on one line, so that it can neither
/// mention anyone nor change the comment's Markdown.
fn code(text: &str) -> String {
    let text = shoal_text::cut_bytes(text.to_owned(), TEST_NAME_BYTES);
    let line: String = (text.chars())
        .map(|character| match character.is_control() {
            true => ' ',
            false => character,
        })
        .collect();
    let mut longest = 0;
    let mut run = 0;
    for character in line.chars() {
        run = if character == '`' { run + 1 } else { 0 };
        longest = longest.max(run);
    }
    let fence = "`".repeat(longest + 1);
    let pad = match line.starts_with('`') || line.ends_with('`') || line.trim().is_empty() {
        true => " ",
        false => "",
    };
    format!("{fence}{pad}{line}{pad}{fence}")
}

#[cfg(test)]
mod tests;
