use agent_sessions::Body;

use super::{Detail, DetailTone};
use crate::{transcript::CallResult, views::thread::plan::StepState};

const SHOWN_LINES: usize = 6;
const TAIL_LINES: usize = 2;

pub(super) fn lines(text: &str) -> usize {
    text.lines().count()
}

pub(super) fn counts(added: usize, removed: usize) -> String {
    format!("(+{added} -{removed})")
}

pub(super) fn edit(removed: &str, added: &str) -> Vec<Detail> {
    let mut details = changed(removed, DetailTone::Removed);
    details.extend(changed(added, DetailTone::Added));
    shorten(details)
}

pub(super) fn written(content: &str) -> Vec<Detail> {
    shorten(changed(content, DetailTone::Added))
}

pub(super) fn patch(patch: &str) -> Vec<Detail> {
    shorten(patch_lines(patch))
}

pub(super) fn steps(steps: Vec<(String, StepState)>) -> Vec<Detail> {
    (steps.into_iter())
        .map(|(name, state)| Detail::new(name, DetailTone::Step(state)))
        .collect()
}

fn changed(text: &str, tone: DetailTone) -> Vec<Detail> {
    text.lines().map(|line| Detail::new(line, tone)).collect()
}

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
