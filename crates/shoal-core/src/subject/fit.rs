//! The text of an issue or PR cut to what one first message holds.
use crate::{
    forge::activity::view::ItemView,
    item_text::{self, Plain, Reactions, Shown},
};

/// The most bytes an item's text takes in a first message. A launch passes
/// that message as one argument, which Linux caps at 128 KiB, and the
/// mode's instructions may share the argument.
pub(super) const ITEM_BYTES: usize = 64 * 1024;

/// What the text of an item leaves out to fit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LeftOut {
    Nothing,
    /// This many of its oldest comments.
    OldestComments(usize),
    /// Everything past where its text stops.
    Rest,
}

/// The text of `view` in at most `limit` bytes: the whole item where it
/// fits, else without the fewest of its oldest comments that make it fit,
/// else cut at the last line that fits.
pub(super) fn fitted(view: &ItemView, limit: usize) -> (String, LeftOut) {
    let whole = text(view);
    if whole.len() <= limit {
        return (whole, LeftOut::Nothing);
    }
    let comments = (view.details.as_ref())
        .and_then(|details| details.comments.as_ref())
        .map_or(0, Vec::len);
    // Fewer comments never make the text longer, so the counts that fit
    // follow those that do not.
    let counts: Vec<usize> = (1..=comments).collect();
    let fits = |dropped: usize| text(&without_oldest_comments(view, dropped)).len() <= limit;
    match counts.get(counts.partition_point(|&dropped| !fits(dropped))) {
        Some(&dropped) => (
            text(&without_oldest_comments(view, dropped)),
            LeftOut::OldestComments(dropped),
        ),
        None => (cut(&whole, limit), LeftOut::Rest),
    }
}

/// The text of `view` as an agent reads it, without color or reactions.
fn text(view: &ItemView) -> String {
    let shown = Shown {
        notes: &[],
        reactions: Reactions::Hidden,
    };
    item_text::item(view, &shown, &Plain)
}

fn without_oldest_comments(view: &ItemView, dropped: usize) -> ItemView {
    let mut view = view.clone();
    if let Some(comments) = (view.details.as_mut()).and_then(|details| details.comments.as_mut()) {
        comments.drain(..dropped.min(comments.len()));
    }
    view
}

/// The lines of `text` that fit in `limit` bytes, or the characters that
/// do when its first line is longer.
fn cut(text: &str, limit: usize) -> String {
    let mut end = limit.min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    let end = text[..end].rfind('\n').map_or(end, |line| line + 1);
    text[..end].to_owned()
}

#[cfg(test)]
mod tests;
