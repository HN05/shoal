use quay_core::views::settings::{Control, SettingRow, SettingsView};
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

/// Draw the settings over the middle of `area`, with the row at `cursor`
/// marked.
pub fn draw(
    frame: &mut Frame,
    area: Rect,
    view: &SettingsView,
    cursor: usize,
    colours: theme::Palette,
) {
    let width = 64.min(area.width.saturating_sub(4)) as usize;
    let lines: Vec<_> = (view.rows.iter().enumerate())
        .flat_map(|(index, row)| row_lines(row, index == cursor, colours, width))
        .collect();
    let inner = panel(frame, area, width as u16, lines.len() as u16 + 1, colours);
    let title = vec![Span::styled("  Settings", theme::bold())];
    let hint = "enter changes · esc closes";
    frame.render_widget(titled(title, hint, width), Rect { height: 1, ..inner });
    let list = Rect {
        y: inner.y + 1,
        height: inner.height.saturating_sub(1),
        ..inner
    };
    frame.render_widget(Paragraph::new(lines), list);
}

/// What `control` is set to, in a word.
pub fn value(control: &Control) -> String {
    match control {
        Control::Toggle { on: true, .. } => "on".to_owned(),
        Control::Toggle { on: false, .. } => "off".to_owned(),
        Control::Choice { options } => (options.iter())
            .find(|option| option.selected)
            .map(|option| option.choose.label.clone())
            .unwrap_or_default(),
    }
}

/// A setting at `columns`: a blank line, its label with its value at the
/// right, then what it does. The one the cursor is on is filled after a
/// bar.
fn row_lines(
    row: &SettingRow,
    on_cursor: bool,
    colours: theme::Palette,
    columns: usize,
) -> Vec<Line<'static>> {
    let lead = || match on_cursor {
        true => Span::styled("▌ ", theme::accent()),
        false => Span::raw("  "),
    };
    let value = value(&row.control);
    let gap = columns.saturating_sub(2 + row.label.width() + value.width() + 2);
    let head = Line::from(vec![
        lead(),
        Span::styled(row.label, theme::bold()),
        Span::raw(" ".repeat(gap)),
        Span::styled(value, theme::accent()),
        Span::raw("  "),
    ]);
    let description = text::truncate(row.description, columns.saturating_sub(4));
    let gap = columns.saturating_sub(2 + description.width());
    let about = Line::from(vec![
        lead(),
        Span::styled(description, theme::dim()),
        Span::raw(" ".repeat(gap)),
    ]);
    let fill = colours.highlight.filter(|_| on_cursor);
    let filled = |line: Line<'static>| match fill {
        Some(fill) => line.patch_style(Style::new().bg(fill)),
        None => line,
    };
    vec![Line::default(), filled(head), filled(about)]
}
