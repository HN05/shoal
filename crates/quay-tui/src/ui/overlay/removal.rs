use quay_core::views::removal::RemovalView;
use ratatui::{
    Frame,
    layout::Rect,
    text::{Line, Span},
    widgets::Paragraph,
};
use unicode_width::UnicodeWidthStr as _;

use super::{panel, titled};
use crate::ui::{text, theme};

const INDENT: &str = "  ";

/// Draw the removal the user is asked to confirm over the middle of
/// `area`.
pub fn draw(frame: &mut Frame, area: Rect, removal: &RemovalView, colours: theme::Palette) {
    let width = 72.min(area.width.saturating_sub(4)) as usize;
    let lines = lines(removal, width);
    let inner = panel(frame, area, width as u16, lines.len() as u16 + 2, colours);
    let hint = match removal.confirm {
        Some(_) => "y removes · esc keeps",
        None => "esc keeps",
    };
    let room = width.saturating_sub(INDENT.len() + hint.width() + 2);
    let title = format!("{INDENT}{}", text::truncate(&removal.title, room));
    let title = vec![Span::styled(title, theme::bold())];
    frame.render_widget(titled(title, hint, width), Rect { height: 1, ..inner });
    let body = Rect {
        y: inner.y + 2,
        height: inner.height.saturating_sub(2),
        ..inner
    };
    frame.render_widget(Paragraph::new(lines), body);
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
