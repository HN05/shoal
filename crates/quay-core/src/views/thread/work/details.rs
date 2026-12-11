//! The lines under a work item: a change's lines, a patch's, a plan's
//! steps and a tool's output, each cut to what an item shows.
use agent_sessions::Body;

use super::{Detail, DetailTone};
use crate::{transcript::CallResult, views::thread::plan::StepState};

/// The most lines of a command's output, or of an edit, a work item shows.
const SHOWN_LINES: usize = 6;
/// How many of those are an output's last lines, when it has more.
const TAIL_LINES: usize = 2;

pub(super) fn lines(text: &str) -> usize {
    text.lines().count()
}

/// How many lines a change adds and removes, such as `(+3 -1)`.
pub(super) fn counts(added: usize, removed: usize) -> String {
    format!("(+{added} -{removed})")
}

/// The lines an edit takes out, then those it puts in.
pub(super) fn edit(removed: &str, added: &str) -> Vec<Detail> {
    let mut details = changed(removed, DetailTone::Removed);
    details.extend(changed(added, DetailTone::Added));
    shorten(details)
}

/// The lines of a file a call writes.
pub(super) fn written(content: &str) -> Vec<Detail> {
    shorten(changed(content, DetailTone::Added))
}

/// The lines a patch adds and removes.
pub(super) fn patch(patch: &str) -> Vec<Detail> {
    shorten(patch_lines(patch))
}

/// The steps of a plan, each with how far it is.
pub(super) fn steps(steps: Vec<(String, StepState)>) -> Vec<Detail> {
    (steps.into_iter())
        .map(|(name, state)| Detail::new(name, DetailTone::Step(state)))
        .collect()
}

fn changed(text: &str, tone: DetailTone) -> Vec<Detail> {
    text.lines().map(|line| Detail::new(line, tone)).collect()
}

/// The lines a patch adds and removes, without its file headers.
fn patch_lines(patch: &str) -> Vec<Detail> {
    (patch.lines())
        .filter(|line| !line.starts_with("+++") && !line.starts_with("---"))
        .filter_map(|line| match line.split_at_checked(1)? {
            ("+", added) => Some(Detail::new(added, DetailTone::Added)),
            ("-", removed) => Some(Detail::new(removed, DetailTone::Removed)),
            _ => None,
        })
        .collect()
}

/// The files a patch names, with how many lines it adds and removes.
pub(super) fn patch_files(patch: &str) -> String {
    let files: Vec<&str> = (patch.lines())
        .filter_map(|line| {
            let named = line.strip_prefix("*** ")?;
            let (_, file) = named.split_once(" File: ")?;
            Some(file.trim())
        })
        .collect();
    let lines = patch_lines(patch);
    let added = (lines.iter())
        .filter(|line| line.tone == DetailTone::Added)
        .count();
    format!(
        "{} {}",
        files.join(", "),
        counts(added, lines.len() - added)
    )
    .trim_start()
    .to_owned()
}

/// `details` cut to the lines an item shows, with how many it leaves out.
fn shorten(mut details: Vec<Detail>) -> Vec<Detail> {
    let hidden = details.len().saturating_sub(SHOWN_LINES);
    if hidden > 0 {
        details.truncate(SHOWN_LINES);
        details.push(left_out(hidden));
    }
    details
}

fn left_out(lines: usize) -> Detail {
    Detail::new(format!("… +{lines} lines"), DetailTone::Muted)
}

/// A result's output: all of a short one, and of a longer one its first
/// lines and, where the event holds them, its last.
pub(super) fn output(result: &CallResult) -> Vec<Detail> {
    let (text, whole) = match &result.output {
        Body::Inline { value } => match value.as_str() {
            Some(text) => (text.to_owned(), true),
            None if value.is_null() => (String::new(), true),
            None => (value.to_string(), true),
        },
        Body::Preview { head, .. } | Body::File { head, .. } => (head.clone(), false),
    };
    let lines: Vec<&str> = text.trim_end().lines().collect();
    let muted = |lines: &[&str]| -> Vec<Detail> {
        (lines.iter())
            .map(|line| Detail::new(*line, DetailTone::Muted))
            .collect()
    };
    if lines.len() <= SHOWN_LINES && whole {
        return muted(&lines);
    }
    if !whole {
        let mut details = muted(&lines[..lines.len().min(SHOWN_LINES)]);
        details.push(Detail::new("…", DetailTone::Muted));
        return details;
    }
    let head = SHOWN_LINES - TAIL_LINES;
    let tail = lines.len() - TAIL_LINES;
    let mut details = muted(&lines[..head]);
    details.push(left_out(tail - head));
    details.extend(muted(&lines[tail..]));
    details
}
