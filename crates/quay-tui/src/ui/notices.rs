use quay_core::views::{NoticeView, Screen, alerts::AlertView, status::Tone};
use ratatui::{
    Frame,
    layout::Rect,
    text::{Line, Span},
    widgets::Paragraph,
};

use super::{text, theme};

/// Draw what `screen` tells the user apart from any thread at the top of
/// `area`, with why what they last asked of the machine failed, and
/// return the rest of the area.
pub fn below(frame: &mut Frame, area: Rect, screen: &Screen, failure: Option<&str>) -> Rect {
    // A column stays free at the right, as beside the view below.
    let columns = area.width.saturating_sub(1) as usize;
    let notices = screen.notices.iter().map(notice);
    let failure = failure.map(failed);
    let alerts = alerts(&screen.alerts, columns);
    let requests = requests(screen.requests_without_space.len());
    let lines: Vec<_> = (notices.chain(failure).chain(requests).chain(alerts)).collect();
    let height = (lines.len() as u16).min(area.height / 3);
    frame.render_widget(Paragraph::new(lines), Rect { height, ..area });
    Rect {
        y: area.y + height,
        height: area.height - height,
        ..area
    }
}

fn notice(notice: &NoticeView) -> Line<'static> {
    Line::from(vec![
        Span::styled(format!(" ✗ {}: ", notice.title), theme::tone_danger()),
        Span::raw(notice.detail.clone()),
        Span::styled("  ctrl+x dismiss", theme::dim()),
    ])
}

fn failed(failure: &str) -> Line<'static> {
    Line::from(vec![
        Span::styled(" ✗ ", theme::tone_danger()),
        Span::raw(failure.to_owned()),
    ])
}

/// That `count` requests wait which no thread shows, and the key that
/// shows them.
fn requests(count: usize) -> Option<Line<'static>> {
    let waits = match count {
        0 => return None,
        1 => "A request waits without a thread".to_owned(),
        count => format!("{count} requests wait without a thread"),
    };
    Some(Line::from(vec![
        Span::styled(" ? ", theme::tone(Tone::Attention)),
        Span::raw(waits),
        Span::styled("  ctrl+r decide", theme::dim()),
    ]))
}

/// The newest of the user's unread `alerts` on one line of `columns`,
/// with how many more there are.
fn alerts(alerts: &[AlertView], columns: usize) -> Option<Line<'static>> {
    let newest = alerts.first()?;
    let about = match &newest.space {
        Some(space) => format!("{space}: "),
        None => String::new(),
    };
    let more = match alerts.len() - 1 {
        0 => String::new(),
        more => format!(" · {more} more"),
    };
    let tail = format!(" · {}{more}", newest.time);
    let fixed = 3 + text::width(&[Span::raw(about.clone()), Span::raw(tail.clone())]);
    let message = newest.text.lines().next().unwrap_or_default();
    Some(Line::from(vec![
        Span::styled(" ! ", theme::tone(Tone::Attention)),
        Span::styled(about, theme::bold()),
        Span::raw(text::truncate(message, columns.saturating_sub(fixed))),
        Span::styled(tail, theme::dim()),
    ]))
}

#[cfg(test)]
mod tests;
