//! What a reviewer is told of the review a request asks for: its first
//! message when it starts, or the message that wakes it.
use std::fmt::Write as _;
use std::num::NonZeroU32;

use crate::{
    model::Workspace,
    reviews::{Review, ReviewId},
    validate::MAX_AGENT_MESSAGE_LEN,
};
use shoal_protocol::threads::Thread;

use super::{Subject, design};

/// The request of review `id` of `subject`, for the reviewer whose
/// workspace `reviewer` has its commit checked out, with the findings of
/// the `earlier` reviews of the same work that fit, and from round
/// `design_check_after` the [design question](design::question).
pub(super) fn message(
    id: ReviewId,
    subject: &Subject,
    reviewer: &Workspace,
    earlier: &[Review],
    design_check_after: Option<NonZeroU32>,
) -> String {
    let mut message = request(id, subject, reviewer);
    message.push_str(&earlier_findings(earlier, message.len()));
    if let Some(question) = design::question(earlier, &subject.head, design_check_after) {
        message.push_str("\n\n");
        message.push_str(&question);
    }
    message
}

/// What review `id` asks of the reviewer in `reviewer`: the work, the
/// commit and the one it is compared with.
fn request(id: ReviewId, subject: &Subject, reviewer: &Workspace) -> String {
    let (head, base) = (subject.head.as_str(), subject.base.as_str());
    let work = match (&subject.pull, &subject.reviewed) {
        (Some(pull), _) => format!(
            "PR {} ({}), its head branch {} against its base branch {}",
            pull.url, pull.title, pull.head, pull.base
        ),
        (None, Some(workspace)) => format!("the committed work of {}", workspace.name),
        (None, None) => "this commit".to_owned(),
    };
    format!(
        "Review {id}: review {work}. Your workspace, {path}, has the commit under review, {head}, \
         checked out; compare it with {base}, as `git diff {base}...{head}` does.",
        path = reviewer.path.display(),
    )
}

/// The list of the `earlier` reviews' findings as resolved, which ends
/// where a message of `written` bytes would pass half an agent message;
/// empty without findings.
fn earlier_findings(earlier: &[Review], written: usize) -> String {
    let findings: Vec<&Thread> = earlier.iter().flat_map(Review::raised).collect();
    if findings.is_empty() {
        return String::new();
    }
    let mut list = "\n\nThe findings of earlier reviews of this work, as resolved:".to_owned();
    let room = MAX_AGENT_MESSAGE_LEN / 2;
    for (listed, thread) in findings.iter().enumerate() {
        let entry = format!(
            "\n- {} ({}){}",
            thread.finding_line(),
            outcome(thread),
            details(thread)
        );
        if written + list.len() + entry.len() > room {
            let left = findings.len() - listed;
            let _ = write!(list, "\n- {left} more are not listed.");
            break;
        }
        list.push_str(&entry);
    }
    list
}

/// What the list of earlier findings adds of `thread` for its recheck,
/// since a reviewer may not read its discussion: the files changed for it,
/// and its latest post.
fn details(thread: &Thread) -> String {
    let mut files: Vec<&str> = Vec::new();
    for file in thread.edits.iter().flat_map(|entry| &entry.files) {
        if !files.contains(&file.path.as_str()) {
            files.push(&file.path);
        }
    }
    let mut details = String::new();
    if !files.is_empty() {
        let _ = write!(details, "; changed {}", files.join(", "));
    }
    if let Some(post) = thread.last_post() {
        let line = post.post.text.replace(['\n', '\t'], " ");
        let line: String = line.chars().take(LATEST_POST_CHARS).collect();
        let _ = write!(details, "; latest post: {line}");
    }
    details
}

/// The longest latest post a listed finding shows, so a long list fits.
const LATEST_POST_CHARS: usize = 200;

/// How `thread` stands, as the list of earlier findings names it.
fn outcome(thread: &Thread) -> String {
    (thread.resolution.as_ref()).map_or_else(
        || "unresolved".to_owned(),
        |resolution| resolution.outcome.describe(),
    )
}

#[cfg(test)]
mod tests;
