//! What a reviewer is told of the review a request asks for: its first
//! message when it starts, or the message that wakes it.
use std::fmt::Write as _;

use crate::{
    model::Workspace,
    reviews::{Review, ReviewId},
    validate::MAX_AGENT_MESSAGE_LEN,
};
use shoal_protocol::threads::Thread;

use super::Subject;

/// The request of review `id` of `subject`, for the reviewer whose
/// workspace `reviewer` has its commit checked out, with the findings of
/// the `earlier` reviews of the same work that fit.
pub(super) fn message(
    id: ReviewId,
    subject: &Subject,
    reviewer: &Workspace,
    earlier: &[Review],
) -> String {
    let (head, base) = (subject.head.as_str(), subject.base.as_str());
    let work = match (&subject.pull, &subject.reviewed) {
        (Some(pull), _) => format!(
            "PR {} ({}), its head branch {} against its base branch {}",
            pull.url, pull.title, pull.head, pull.base
        ),
        (None, Some(workspace)) => format!("the committed work of {}", workspace.name),
        (None, None) => "this commit".to_owned(),
    };
    let mut message = format!(
        "Review {id}: review {work}. Your workspace, {path}, has the commit under review, {head}, \
         checked out; compare it with {base}, as `git diff {base}...{head}` does.",
        path = reviewer.path.display(),
    );
    let findings: Vec<&Thread> = (earlier.iter())
        .flat_map(|review| review.threads.iter().chain(&review.reopened))
        .collect();
    if !findings.is_empty() {
        message.push_str("\n\nThe findings of earlier reviews of this work, as resolved:");
        let room = MAX_AGENT_MESSAGE_LEN / 2;
        for (listed, thread) in findings.iter().enumerate() {
            let entry = format!(
                "\n- {} ({}){}",
                thread.finding_line(),
                outcome(thread),
                details(thread)
            );
            if message.len() + entry.len() > room {
                let left = findings.len() - listed;
                let _ = write!(message, "\n- {left} more are not listed.");
                break;
            }
            message.push_str(&entry);
        }
    }
    message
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
