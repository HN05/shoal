use quay_core::views::{Kept, NoticeView, Screen, alerts::AlertView, status::Tone};
use ratatui::{
    Frame,
    layout::Rect,
    text::{Line, Span},
    widgets::Paragraph,
};
use unicode_width::UnicodeWidthStr as _;

use super::{text, theme};

const INDENT: &str = "   ";
const KEYS_GAP: &str = "  ";
const ALERTS_KEY: &str = "  ctrl+n read";
/// How many columns of an alert's message its key leaves it, or the
/// message whole.
const MESSAGE_ROOM: usize = 24;

/// The most lines of the text it keeps that a notice shows.
const KEPT_ROWS: usize = 4;

/// Draw what `screen` tells the user apart from any thread at the top of
/// `area`, with why what they last asked of the machine failed, and
/// return the rest of the area. The text the first notice keeps was just
/// `copied` or not.
pub fn below(
    frame: &mut Frame,
    area: Rect,
    screen: &Screen,
    failure: Option<&str>,
    copied: bool,
) -> Rect {
    // A column stays free at the right, as beside the view below.
    let columns = area.width.saturating_sub(1) as usize;
    let first = Some(copied).into_iter().chain(std::iter::repeat(false));
    let notices = (screen.notices.iter().zip(first))
        .flat_map(|(shown, copied)| notice(shown, columns, copied));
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

/// A notice at `columns`: what it tells, wrapped under its mark, and its
/// keys, then the text it keeps, which `ctrl+y` copies whole.
fn notice(notice: &NoticeView, columns: usize, copied: bool) -> Vec<Line<'static>> {
    let keys = match (&notice.kept, copied) {
        (None, _) => "ctrl+x dismiss",
        (Some(Kept::Unsent(_)), false) => "ctrl+y copy what you wrote · ctrl+x dismiss",
        (Some(Kept::Commands(_)), false) => "ctrl+y copy the commands · ctrl+x dismiss",
        (Some(_), true) => "copied · ctrl+x dismiss",
    };
    let told = [
        Span::styled(format!("{}: ", notice.title), theme::tone_danger()),
        Span::raw(notice.detail.clone()),
    ];
    let mark = [Span::styled(" ✗ ", theme::tone_danger())];
    let told = text::wrap(&told, columns, &mark, &[Span::raw(INDENT)]);
    let kept = (notice.kept.iter()).flat_map(|kept| kept_lines(kept.text(), columns));
    with_keys(told, keys, columns)
        .into_iter()
        .chain(kept)
        .collect()
}

/// `lines` with `keys` after the last of them where they fit whole, else
/// on a line of their own.
fn with_keys(mut lines: Vec<Line<'static>>, keys: &str, columns: usize) -> Vec<Line<'static>> {
    let keys = Span::styled(keys.to_owned(), theme::dim());
    match lines.last_mut() {
        Some(last) if last.width() + KEYS_GAP.len() + keys.width() <= columns => {
            last.push_span(KEYS_GAP);
            last.push_span(keys);
        }
        _ => lines.push(Line::from(vec![Span::raw(INDENT), keys])),
    }
    lines
}

/// The first lines of the `text` a notice keeps, and how many more it has.
fn kept_lines(text: &str, columns: usize) -> Vec<Line<'static>> {
    let indent = [Span::raw(INDENT)];
    let mut lines = text::wrap(&[Span::raw(text.to_owned())], columns, &indent, &indent);
    let more = lines.len().saturating_sub(KEPT_ROWS);
    lines.truncate(KEPT_ROWS);
    if more > 0 {
        let more = format!("{INDENT}… {more} more lines");
        lines.push(Line::styled(more, theme::dim()));
    }
    lines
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
/// with how many more there are, and the key that shows them where the
/// message keeps its room.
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
    let message = newest.text.lines().next().unwrap_or_default();
    let tail = |key: &str| format!(" · {}{more}{key}", newest.time);
    let lead = 3 + about.width();
    let room = |tail: &str| columns.saturating_sub(lead + tail.width());
    let tail = match room(&tail(ALERTS_KEY)) >= message.width().min(MESSAGE_ROOM) {
        true => tail(ALERTS_KEY),
        false => tail(""),
    };
    Some(Line::from(vec![
        Span::styled(" ! ", theme::tone(Tone::Attention)),
        Span::styled(about, theme::bold()),
        Span::raw(text::truncate(message, room(&tail))),
        Span::styled(tail, theme::dim()),
    ]))
}

#[cfg(test)]
mod tests;
