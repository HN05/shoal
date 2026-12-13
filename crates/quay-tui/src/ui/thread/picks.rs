//! What a question offers to pick as lines: what its surface notes, then
//! each pick after its number.
use std::ops::Range;

use quay_core::views::{
    status::Tone,
    thread::{Offered, QuestionCard},
};
use ratatui::text::{Line, Span};
use unicode_width::UnicodeWidthStr as _;

use super::timeline::PROMPT;
use crate::ui::{text, theme};

const INDENT: &str = "  ";
/// The lines that count the picks before and after those that show.
const HIDDEN_ROWS: usize = 2;

/// What a question offers as lines, and which of them holds the marked
/// pick.
pub struct Offer {
    pub lines: Vec<Line<'static>>,
    pub marked: usize,
}

/// What `card` offers in at most `rows` lines, where its picks leave room
/// to show the one at `choice`.
pub fn offer(card: &QuestionCard, choice: usize, columns: usize, rows: usize) -> Offer {
    let mut lines = vec![heading(card, columns)];
    lines.extend(notes(card, columns));
    lines.push(Line::default());
    let marked = choice.min(card.offered.len().saturating_sub(1));
    let shown = shown(card.offered.len(), marked, rows.saturating_sub(lines.len()));
    let room = columns.saturating_sub(INDENT.len());
    lines.extend(hidden(shown.start, "before"));
    let marked_line = lines.len() + marked - shown.start;
    lines.extend(
        (card.offered.iter().enumerate())
            .skip(shown.start)
            .take(shown.len())
            .map(|(index, offered)| pick(index, offered, index == marked, room)),
    );
    lines.extend(hidden(card.offered.len() - shown.end, "more"));
    Offer {
        lines,
        marked: marked_line,
    }
}

fn shown(count: usize, marked: usize, rows: usize) -> Range<usize> {
    if count <= rows {
        return 0..count;
    }
    let fit = rows.saturating_sub(HIDDEN_ROWS).max(1);
    let first = (marked + 1).saturating_sub(fit);
    first..(first + fit).min(count)
}

fn hidden(count: usize, side: &str) -> Option<Line<'static>> {
    (count > 0).then(|| Line::styled(format!("{INDENT}… {count} {side}"), theme::dim()))
}

fn heading(card: &QuestionCard, columns: usize) -> Line<'static> {
    let number = format!("{INDENT}{}", card.number);
    let room = columns.saturating_sub(number.len() + 3);
    Line::from(vec![
        Span::styled(number, theme::tone(Tone::Attention)),
        Span::styled(
            format!(" · {}", text::truncate(&card.title, room)),
            theme::bold(),
        ),
    ])
}

pub fn notes(card: &QuestionCard, columns: usize) -> Vec<Line<'static>> {
    let indent = [Span::raw(INDENT)];
    (card.notes.iter())
        .flat_map(|note| {
            let note = [Span::styled(note.clone(), theme::dim())];
            text::wrap(&note, columns, &indent, &indent)
        })
        .collect()
}

fn pick(index: usize, offered: &Offered, marked: bool, columns: usize) -> Line<'static> {
    let recommended = match offered.recommended {
        true => " · recommended",
        false => "",
    };
    let number = format!("{}. ", index + 1);
    let room = columns.saturating_sub(number.len() + recommended.width());
    let label = format!("{number}{}", text::truncate(&offered.pick.label, room));
    let (lead, style) = match marked {
        true => (PROMPT, theme::accent().patch(theme::bold())),
        false => (INDENT, ratatui::style::Style::new()),
    };
    Line::from(vec![
        Span::styled(format!("{lead}{label}"), style),
        Span::styled(recommended, theme::dim()),
    ])
}

#[cfg(test)]
mod tests;
