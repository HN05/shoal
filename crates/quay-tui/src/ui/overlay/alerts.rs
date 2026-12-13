use quay_core::views::alerts::AlertView;
use ratatui::{
    Frame,
    layout::Rect,
    style::Style,
    text::{Line, Span},
    widgets::Paragraph,
};
use unicode_width::UnicodeWidthStr as _;

use super::{panel, titled};
use crate::ui::{text, theme};

/// How many lines of an alert's text show.
const TEXT_LINES: usize = 3;

/// Draw the user's unread `alerts` over the middle of `area`, with the one
/// at `cursor` marked and within what shows.
pub fn draw(
    frame: &mut Frame,
    area: Rect,
    alerts: &[AlertView],
    cursor: usize,
    colours: theme::Palette,
) {
    let width = 76.min(area.width.saturating_sub(4)) as usize;
    let cursor = cursor.min(alerts.len().saturating_sub(1));
    let mut lines = Vec::new();
    let mut cursor_end = 0;
    for (index, alert) in alerts.iter().enumerate() {
        lines.extend(alert_lines(alert, index == cursor, colours, width));
        if index == cursor {
            cursor_end = lines.len();
        }
    }
    let inner = panel(frame, area, width as u16, lines.len() as u16 + 1, colours);
    let title = match alerts.len() {
        1 => "  1 unread alert".to_owned(),
        count => format!("  {count} unread alerts"),
    };
    let title = vec![Span::styled(title, theme::bold())];
    let hint = "x read · X all · enter open · esc";
    frame.render_widget(titled(title, hint, width), Rect { height: 1, ..inner });
    let list = Rect {
        y: inner.y + 1,
        height: inner.height.saturating_sub(1),
        ..inner
    };
    let first = cursor_end.saturating_sub(list.height as usize);
    let shown: Vec<_> = (lines.into_iter().skip(first))
        .take(list.height as usize)
        .collect();
    frame.render_widget(Paragraph::new(shown), list);
}

/// An alert at `columns`: a blank line, whom it is about with when it came
/// at the right, then the first lines of its text. The one the cursor is
/// on is filled after a bar.
fn alert_lines(
    alert: &AlertView,
    on_cursor: bool,
    colours: theme::Palette,
    columns: usize,
) -> Vec<Line<'static>> {
    let lead = || match on_cursor {
        true => Span::styled("▌ ", theme::accent()),
        false => Span::raw("  "),
    };
    let fill = colours.highlight.filter(|_| on_cursor);
    let filled = |mut line: Line<'static>| {
        let gap = columns.saturating_sub(line.width());
        line.push_span(Span::raw(" ".repeat(gap)));
        match fill {
            Some(fill) => line.patch_style(Style::new().bg(fill)),
            None => line,
        }
    };
    let mut lines = vec![Line::default(), filled(head(alert, lead(), columns))];
    lines.extend(told(alert, &lead(), columns).into_iter().map(filled));
    lines
}

/// The space and machine an alert is about, and when it came at the right.
fn head(alert: &AlertView, lead: Span<'static>, columns: usize) -> Line<'static> {
    let about = match (&alert.space, &alert.machine) {
        (Some(space), Some(machine)) => format!("{space} · {machine}"),
        (Some(name), None) | (None, Some(name)) => name.clone(),
        (None, None) => "Shoal".to_owned(),
    };
    let room = columns.saturating_sub(2 + alert.time.width() + 3);
    let about = text::truncate(&about, room);
    let gap = columns.saturating_sub(2 + about.width() + alert.time.width() + 2);
    Line::from(vec![
        lead,
        Span::styled(about, theme::bold()),
        Span::raw(" ".repeat(gap)),
        Span::styled(alert.time.clone(), theme::dim()),
        Span::raw("  "),
    ])
}

/// The first lines of what an alert tells, the last cut where more follow.
fn told(alert: &AlertView, lead: &Span<'static>, columns: usize) -> Vec<Line<'static>> {
    let lead = std::slice::from_ref(lead);
    let room = columns.saturating_sub(2);
    let mut lines = text::wrap(&[Span::raw(alert.text.clone())], room, lead, lead);
    if lines.len() > TEXT_LINES {
        lines.truncate(TEXT_LINES);
        let last = lines.pop().map(|line| line.to_string()).unwrap_or_default();
        let cut = text::truncate(&format!("{last} …"), room);
        lines.push(Line::raw(cut));
    }
    lines
}

#[cfg(test)]
mod tests;
