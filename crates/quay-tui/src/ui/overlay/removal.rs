use quay_core::views::removal::RemovalView;
use ratatui::{
    Frame,
    layout::Rect,
    text::{Line, Span},
    widgets::Paragraph,
};
use unicode_width::UnicodeWidthStr as _;

use super::{panel, titled};
use crate::{
    shell::RemovalState,
    ui::{text, theme},
};

const INDENT: &str = "  ";

/// Draw the removal the user is asked to confirm over the middle of
/// `area`, from the line `shown` is scrolled to or the last that still
/// fills the panel. Return how many lines of what a checked removal takes
/// lie below those the panel shows from the start.
pub fn draw(
    frame: &mut Frame,
    area: Rect,
    removal: &RemovalView,
    shown: RemovalState,
    colours: theme::Palette,
) -> Option<usize> {
    let width = 72.min(area.width.saturating_sub(4)) as usize;
    let lines = lines(removal, width);
    let inner = panel(frame, area, width as u16, lines.len() as u16 + 2, colours);
    let body = Rect {
        y: inner.y + 2,
        height: inner.height.saturating_sub(2),
        ..inner
    };
    let hidden = lines.len().saturating_sub(body.height as usize);
    let scroll = shown.scroll.min(hidden);
    let hint = match (&removal.confirm, hidden) {
        (None, _) => "esc keeps",
        (Some(_), 0) => "y removes · esc keeps",
        (Some(_), _) if shown.end_shown == Some(true) || scroll == hidden => {
            "j k scroll · y removes · esc keeps"
        }
        (Some(_), _) => "j k scroll to the end · esc keeps",
    };
    let room = width.saturating_sub(INDENT.len() + hint.width() + 2);
    let title = format!("{INDENT}{}", text::truncate(&removal.title, room));
    let title = vec![Span::styled(title, theme::bold())];
    frame.render_widget(titled(title, hint, width), Rect { height: 1, ..inner });
    let shown: Vec<_> = (lines.into_iter().skip(scroll))
        .take(body.height as usize)
        .collect();
    frame.render_widget(Paragraph::new(shown), body);
    removal.confirm.as_ref().map(|_| hidden)
}

/// What the removal takes, `columns` wide: each loss, then the files it
/// deletes, or that the daemon has yet to say.
fn lines(removal: &RemovalView, columns: usize) -> Vec<Line<'static>> {
    if removal.confirm.is_none() {
        let checking = format!("{INDENT}Checking what this removes…");
        return vec![Line::styled(checking, theme::dim())];
    }
    let room = columns.saturating_sub(INDENT.len());
    let indent = [Span::raw(INDENT)];
    let mut lines: Vec<Line<'static>> = (removal.losses.iter())
        .flat_map(|loss| text::wrap(&[Span::raw(loss.clone())], room, &indent, &indent))
        .collect();
    if !removal.changed_files.is_empty() {
        lines.push(Line::default());
        lines.extend(removal.changed_files.iter().map(|file| {
            let file = text::truncate(file, room.saturating_sub(2 * INDENT.len()));
            Line::styled(format!("{INDENT}{INDENT}{file}"), theme::dim())
        }));
    }
    lines
}

#[cfg(test)]
mod tests;
