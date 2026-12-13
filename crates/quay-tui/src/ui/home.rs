use ratatui::{
    Frame,
    layout::{Alignment, Rect},
    text::{Line, Span},
    widgets::Paragraph,
};

use super::theme;

const WORDMARK: [&str; 2] = ["█▀█ █ █ ▄▀█ █▄█", "▀▀█ █▄█ █▀█  █ "];

/// The keys that lead somewhere from a view that shows no thread.
const KEYS: &[(&str, &str)] = &[
    ("j k", "move"),
    ("l", "open"),
    ("n", "new thread"),
    (":", "commands"),
    ("?", "shortcuts"),
];

/// Draw what shows while no thread does: Quay's name over the keys that
/// lead to one, a third of the way down `area`.
pub fn draw(frame: &mut Frame, area: Rect) {
    let lines = lines();
    let height = (lines.len() as u16).min(area.height);
    let shown = Rect {
        y: area.y + (area.height - height) / 3,
        height,
        ..area
    };
    frame.render_widget(Paragraph::new(lines).alignment(Alignment::Center), shown);
}

fn lines() -> Vec<Line<'static>> {
    let wordmark = WORDMARK.map(|row| Line::styled(row, theme::bold()));
    let hint = Line::styled("Open a thread, or start one in a project.", theme::dim());
    let mut lines = wordmark.to_vec();
    lines.extend([Line::default(), hint, Line::default(), keys()]);
    lines
}

fn keys() -> Line<'static> {
    let mut spans = Vec::new();
    for (index, (key, does)) in KEYS.iter().enumerate() {
        if index > 0 {
            spans.push(Span::raw("   "));
        }
        spans.push(Span::raw(*key));
        spans.push(Span::styled(format!(" {does}"), theme::dim()));
    }
    Line::from(spans)
}
