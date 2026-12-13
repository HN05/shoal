use quay_core::views::thread::ApprovalCard;
use ratatui::{Frame, layout::Rect, text::Span, widgets::Paragraph};

use super::{panel, titled};
use crate::ui::{theme, thread};

/// Draw the first of `requests`, which no thread shows, over the middle
/// of `area`, with the option at `choice` marked.
pub fn draw(
    frame: &mut Frame,
    area: Rect,
    requests: &[ApprovalCard],
    choice: usize,
    colours: theme::Palette,
) {
    let Some(card) = requests.first() else {
        return;
    };
    let width = 76.min(area.width.saturating_sub(4)) as usize;
    let lines = thread::approval::lines(card, choice, colours, width.saturating_sub(2));
    let inner = panel(frame, area, width as u16, lines.len() as u16 + 2, colours);
    let title = match requests.len() {
        1 => "  A request without a thread".to_owned(),
        count => format!("  A request without a thread · 1 of {count}"),
    };
    let title = vec![Span::styled(title, theme::bold())];
    frame.render_widget(titled(title, "esc", width), Rect { height: 1, ..inner });
    let body = Rect {
        y: inner.y + 2,
        height: inner.height.saturating_sub(2),
        ..inner
    };
    frame.render_widget(Paragraph::new(lines), body);
}
