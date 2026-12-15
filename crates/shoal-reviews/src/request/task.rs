//! What a reviewer is told of the review a request asks for: its first
//! message when it starts, or the message that wakes it.
use std::fmt::Write as _;
use std::num::NonZeroU32;

use crate::{model::Workspace, reviews::Review, validate::MAX_AGENT_MESSAGE_LEN};
use shoal_protocol::threads::Thread;
use shoal_selectors::Selector;

use super::{Subject, design};

/// What a request asked of a reviewer: `review` of `subject`, for the
/// reviewer whose workspace `reviewer` has its commit checked out, and
/// under `unit = "commit"`, the reviews of each commit, `review` the first.
pub(super) struct Asked<'a> {
    pub review: Selector,
    pub subject: &'a Subject,
    pub reviewer: &'a Workspace,
    pub parts: &'a [Review],
}

/// The request `asked`, with the findings of the `earlier` reviews of the
/// same work that fit, and from round `design_check_after` the
/// [design question](design::question).
pub(super) fn message(
    asked: &Asked<'_>,
    earlier: &[Review],
    design_check_after: Option<NonZeroU32>,
) -> String {
    let mut message = request(asked);
    message.push_str(&earlier_findings(earlier, message.len()));
    if let Some(question) = design::question(earlier, &asked.subject.head, design_check_after) {
        message.push_str("\n\n");
        message.push_str(&question);
    }
    message
}

/// What `asked` asks of the reviewer: the work, the commit and the one it
/// is compared with, and each commit it reviews on its own.
fn request(asked: &Asked<'_>) -> String {
    let Asked {
        review,
        subject,
        reviewer,
        parts,
    } = asked;
    let (head, base) = (subject.head.as_str(), subject.base.as_str());
    let work = match (&subject.pull, &subject.reviewed) {
        (Some(pull), _) => format!(
            "PR {} ({}), its head branch {} against its base branch {}",
            pull.url, pull.title, pull.head, pull.base
        ),
        (None, Some(workspace)) => format!("the committed work of {}", workspace.name),
        (None, None) => "this commit".to_owned(),
    };
    let path = reviewer.path.display();
    if parts.is_empty() {
        return format!(
            "{review}: review {work}. Your workspace, {path}, has the commit under review, \
             {head}, checked out; compare it with {base}, as `git diff {base}...{head}` does."
        );
    }
    let mut message = format!(
        "Review {work} commit by commit. Your workspace, {path}, has the series' last commit, \
         {head}, checked out. Read the whole series first for context, as `git log --reverse \
         --patch {base}..{head}` shows it. Then review each commit below on its own, in order, \
         as `git show <commit>` shows it: its findings go to its review, and `shoal review \
         submit` submits it and moves you to the next. Raise a finding about a later commit \
         that a commit breaks in that commit's review. The commits not listed keep their \
         earlier reviews.\n"
    );
    message.push_str(&commit_lines(parts));
    message
}

/// One line per review of `parts`, with its commit and subject, which end
/// at a quarter of an agent message, naming the reviews left out.
fn commit_lines(parts: &[Review]) -> String {
    let mut lines = String::new();
    for (shown, part) in parts.iter().enumerate() {
        let (Some(commit), Some(of)) = (&part.head, &part.part) else {
            continue;
        };
        let line = format!("\n- {}: {} {}", part.selector(), commit.short(), of.subject);
        let line: String = line.chars().take(COMMIT_LINE_CHARS).collect();
        if lines.len() + line.len() > MAX_AGENT_MESSAGE_LEN / 4 {
            let last = parts.last().unwrap_or(part);
            let _ = write!(
                lines,
                "\n- Reviews {} to {}: the {} commits after these, in the series' order; \
                 shoal view names each one's commit.",
                part.selector(),
                last.selector(),
                parts.len() - shown
            );
            break;
        }
        lines.push_str(&line);
    }
    lines
}

/// The longest line a commit takes in a series request, so a long series
/// leaves room for the earlier findings.
const COMMIT_LINE_CHARS: usize = 160;

/// The list of the `earlier` reviews' findings as resolved, which ends
/// where a message of `written` bytes would pass half an agent message;
/// empty without findings.
fn earlier_findings(earlier: &[Review], written: usize) -> String {
    let findings: Vec<(&Review, &Thread)> = (earlier.iter())
        .flat_map(|review| review.raised().map(move |thread| (review, thread)))
        .collect();
    if findings.is_empty() {
        return String::new();
    }
    let mut list = "\n\nThe findings of earlier reviews of this work, as resolved:".to_owned();
    let room = MAX_AGENT_MESSAGE_LEN / 2;
    for (listed, (review, thread)) in findings.iter().enumerate() {
        let entry = format!(
            "\n- {}{} ({}){}",
            thread.finding_line(),
            on_commit(review),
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

/// The commit a finding of `review` is on, for a review of one commit: a
/// fix amends that commit, whose new version the reviewer checks.
fn on_commit(review: &Review) -> String {
    match (&review.head, &review.part) {
        (Some(commit), Some(part)) => format!(" [on commit {} {}]", commit.short(), part.subject),
        _ => String::new(),
    }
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
